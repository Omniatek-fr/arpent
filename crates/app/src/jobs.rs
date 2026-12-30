//! Long operations: one thread each, followed by the interface through events.
use arpent_engine::{
    Error, ErrorCode, Result, Skipped, Target, Task,
    archive::{Manifest, Phase},
    ops::OpReport,
    task::Progress,
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};

/// Finished jobs kept in the list.
const KEPT: usize = 50;
const TICK: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JobKind {
    Scan,
    Copy,
    Move,
    Delete,
    Archive,
    DeleteSource,
    Open,
    Duplicates,
    SetAside,
    RestoreAside,
    EmptyAside,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JobState {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveResult {
    pub source: Target,
    pub archive: Target,
    pub files: u64,
    pub source_bytes: u64,
    pub archive_bytes: u64,
    pub skipped: Vec<Skipped>,
    pub can_delete_source: bool,
    pub source_to_trash: bool,
}

/// `Job` in `api.ts`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: u64,
    pub kind: JobKind,
    pub title: String,
    pub location: String,
    pub state: JobState,
    pub phase: Phase,
    pub progress: Progress,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub error: Option<Error>,
    pub report: Option<OpReport>,
    pub archive: Option<ArchiveResult>,
}

/// What a job gives back.
#[derive(Default)]
pub struct Output {
    pub report: Option<OpReport>,
    pub archive: Option<(ArchiveResult, Manifest)>,
}

struct Slot {
    job: Job,
    task: Task,
    /// What the archive holds, until its source is deleted or the job dismissed.
    manifest: Option<Arc<Manifest>>,
}

#[derive(Clone)]
pub struct Jobs(Arc<Inner>);

struct Inner {
    slots: Mutex<BTreeMap<u64, Slot>>,
    next: AtomicU64,
    emit: Box<dyn Fn(&Job) + Send + Sync>,
}

impl Jobs {
    pub fn new(emit: impl Fn(&Job) + Send + Sync + 'static) -> Self {
        let jobs = Self(Arc::new(Inner { slots: Mutex::default(), next: AtomicU64::new(1), emit: Box::new(emit) }));
        let weak = Arc::downgrade(&jobs.0);
        std::thread::spawn(move || {
            while let Some(inner) = weak.upgrade() {
                Jobs(inner).publish_progress();
                std::thread::sleep(TICK);
            }
        });
        jobs
    }

    fn slots(&self) -> MutexGuard<'_, BTreeMap<u64, Slot>> {
        self.0.slots.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn publish_progress(&self) {
        // The lock is held while emitting, here and in `finish`, so that the interface never
        // receives an older state after a newer one.
        for slot in self.slots().values_mut().filter(|s| s.job.state == JobState::Running) {
            let progress = slot.task.progress();
            if progress != slot.job.progress {
                slot.job.progress = progress;
                (self.0.emit)(&slot.job);
            }
        }
    }

    /// Starts `work` in its own thread. The location is the one that `work` changes or reads.
    pub fn start(
        &self,
        kind: JobKind,
        title: String,
        location: String,
        work: impl FnOnce(&JobContext) -> Result<Output> + Send + 'static,
    ) -> u64 {
        let id = self.0.next.fetch_add(1, Relaxed);
        let task = Task::new();
        let job = Job {
            id,
            kind,
            title,
            location,
            state: JobState::Running,
            phase: Phase::Working,
            progress: Progress::default(),
            started_at: now_ms(),
            finished_at: None,
            error: None,
            report: None,
            archive: None,
        };
        {
            let mut slots = self.slots();
            (self.0.emit)(&job);
            slots.insert(id, Slot { job, task: task.clone(), manifest: None });
            let finished: Vec<u64> =
                slots.iter().filter(|(_, s)| s.job.state != JobState::Running).map(|(id, _)| *id).collect();
            for old in finished.iter().take(finished.len().saturating_sub(KEPT)) {
                slots.remove(old);
            }
        }
        let jobs = self.clone();
        std::thread::spawn(move || {
            let context = JobContext { id, task, jobs: jobs.clone() };
            let result = catch_unwind(AssertUnwindSafe(|| work(&context)))
                .unwrap_or_else(|_| Err(Error::new(ErrorCode::Io, "internal error, see the log")));
            jobs.finish(id, result);
        });
        id
    }

    fn finish(&self, id: u64, result: Result<Output>) {
        let mut slots = self.slots();
        let Some(slot) = slots.get_mut(&id) else { return };
        slot.job.progress = slot.task.progress();
        slot.job.finished_at = Some(now_ms());
        match result {
            Ok(output) => {
                slot.job.state = JobState::Done;
                slot.job.report = output.report;
                if let Some((result, manifest)) = output.archive {
                    slot.manifest = result.can_delete_source.then(|| Arc::new(manifest));
                    slot.job.archive = Some(result);
                }
            }
            Err(e) => {
                slot.job.state = if e.code == ErrorCode::Cancelled { JobState::Cancelled } else { JobState::Failed };
                slot.job.error = Some(e);
            }
        }
        (self.0.emit)(&slot.job);
    }

    pub fn list(&self) -> Vec<Job> {
        self.slots().values().map(|s| s.job.clone()).collect()
    }

    pub fn cancel(&self, id: u64) {
        if let Some(slot) = self.slots().get(&id) {
            slot.task.cancel();
        }
    }

    /// Removes a finished job from the list.
    pub fn dismiss(&self, id: u64) {
        let mut slots = self.slots();
        if slots.get(&id).is_some_and(|s| s.job.state != JobState::Running) {
            slots.remove(&id);
        }
    }

    pub fn running(&self) -> usize {
        self.slots().values().filter(|s| s.job.state == JobState::Running).count()
    }

    /// Whether one of these is running.
    pub fn is_running(&self, kinds: &[JobKind]) -> bool {
        self.slots().values().any(|s| s.job.state == JobState::Running && kinds.contains(&s.job.kind))
    }

    /// Waits for the end of another job, which `task` then also cancels.
    pub fn wait(&self, id: u64, task: &Task) -> Result<()> {
        loop {
            match self.slots().get(&id).map(|s| (s.job.state, s.job.error.clone())) {
                Some((JobState::Running, _)) => {}
                Some((_, Some(e))) => return Err(e),
                _ => return Ok(()),
            }
            if let Err(e) = task.check() {
                self.cancel(id);
                return Err(e);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn running_scan(&self, location: &str) -> Option<u64> {
        self.slots()
            .values()
            .find(|s| s.job.state == JobState::Running && s.job.kind == JobKind::Scan && s.job.location == location)
            .map(|s| s.job.id)
    }

    /// Stops everything and waits a little for the unfinished files to be removed.
    pub fn stop_all(&self, limit: Duration) {
        self.slots().values().for_each(|s| s.task.cancel());
        let start = std::time::Instant::now();
        while self.running() > 0 && start.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Takes the manifest of a finished archive, so that its source is deleted only once.
    pub fn take_manifest(&self, id: u64) -> Option<(ArchiveResult, Arc<Manifest>)> {
        let mut slots = self.slots();
        let slot = slots.get_mut(&id)?;
        let result = slot.job.archive.clone()?;
        Some((result, slot.manifest.take()?))
    }

    /// Gives it back when the deletion failed: it remembers what was deleted, and the user may
    /// try again.
    pub fn restore_manifest(&self, id: u64, manifest: Arc<Manifest>) {
        if let Some(slot) = self.slots().get_mut(&id) {
            slot.manifest = Some(manifest);
        }
    }
}

pub struct JobContext {
    id: u64,
    pub task: Task,
    jobs: Jobs,
}

impl JobContext {
    pub fn set_phase(&self, phase: Phase) {
        if let Some(slot) = self.jobs.slots().get_mut(&self.id) {
            slot.job.phase = phase;
            slot.job.progress = slot.task.progress();
            (self.jobs.0.emit)(&slot.job);
        }
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
