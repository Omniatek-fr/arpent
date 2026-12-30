//! Duplicate files: the results of the last search, and what was set aside.
use crate::{
    core::{Core, lock, read, title_of},
    jobs::{JobContext, JobKind, Output, now_ms},
};
use arpent_engine::{
    Error, ErrorCode, RelPath, Result, Target, Task, Volume,
    dups::{
        self, ASIDE_FOLDER, Batch, Candidates, FileCopy, Found, Group, HashCache, Move, Outcome, Pair, Params, Place,
        SetAside, Side, Source, has_pairs, is_searched, looks_like_program, pairs_of,
    },
    ops::OpReport,
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

const PAIRS_SHOWN: usize = 500;
const GROUPS_SHOWN: usize = 200;
const COPIES_SHOWN: usize = 100;
const COPIES_IN_PAGE: usize = 2000;
const PAGE: usize = 1000;
const TICK: Duration = Duration::from_millis(500);
const REFRESH: Duration = Duration::from_secs(2);
/// An older scan is made again: too many files would be missed.
const SCAN_AGE_MS: i64 = 24 * 3600 * 1000;
/// These change files or the results: one at a time.
const EXCLUSIVE: [JobKind; 4] = [JobKind::Duplicates, JobKind::SetAside, JobKind::RestoreAside, JobKind::EmptyAside];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateParams {
    pub places: Vec<Target>,
    pub min_size: u64,
    pub across: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicatePair {
    pub id: u32,
    pub a: Side,
    pub b: Side,
    pub files: u64,
    pub bytes: u64,
    pub files_in_a: Option<u64>,
    pub files_in_b: Option<u64>,
    /// Those that the search left out too.
    pub all_in_a: Option<u64>,
    pub all_in_b: Option<u64>,
    pub rows: usize,
    pub program: bool,
    pub across_disks: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DuplicateGroup {
    pub id: u32,
    pub size: u64,
    pub count: usize,
    /// The first ones.
    pub copies: Vec<FileCopy>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchState {
    Running,
    Complete,
    Stopped,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateResults {
    pub params: DuplicateParams,
    pub search: u64,
    pub job: u64,
    pub state: SearchState,
    pub groups: usize,
    pub files: u64,
    pub excess: u64,
    pub pairs: Vec<DuplicatePair>,
    pub more_pairs: usize,
    pub unpaired: usize,
    pub same_file: u64,
    pub top: Vec<DuplicateGroup>,
}

#[derive(Debug, Serialize)]
pub struct MatchedFile {
    pub group: u32,
    pub size: u64,
    pub a: FileCopy,
    pub b: FileCopy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PairSide {
    A,
    B,
}

#[derive(Debug, Deserialize)]
pub struct Removal {
    pub id: u32,
    pub remove: Vec<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum SetAsideRequest {
    Pair { search: u64, pair: u32, side: PairSide },
    Groups { search: u64, groups: Vec<Removal> },
}

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetAsidePlan {
    pub files: u64,
    pub bytes: u64,
    pub kept: u64,
    pub program: bool,
    pub across_disks: bool,
}

#[derive(Debug, Serialize)]
pub struct AsideFile {
    path: String,
    size: u64,
}

struct Results {
    params: DuplicateParams,
    search: u64,
    job: u64,
    state: SearchState,
    /// A group is known by its index, as long as `search` is the same.
    groups: Vec<Group>,
    /// Indexes of the groups, the most to gain first.
    order: Vec<u32>,
    pairs: Vec<DuplicatePair>,
    matches: HashMap<u32, Vec<(u32, u32, u32)>>,
    more_pairs: usize,
    same_file: u64,
    /// A pair keeps its number while more files are found.
    numbers: HashMap<(Side, Side), u32>,
    disks: HashMap<String, String>,
    volumes: HashMap<String, Arc<dyn Volume>>,
    arranged: Instant,
    /// How long that took: it must stay a small part of the time.
    cost: Duration,
}

pub struct Duplicates {
    hashes: HashCache,
    aside: SetAside,
    results: Mutex<Option<Results>>,
    /// Held while one of the `EXCLUSIVE` jobs starts.
    starting: Mutex<()>,
    next: AtomicU64,
    changed: Box<dyn Fn() + Send + Sync>,
}

impl Duplicates {
    pub fn new(data: &Path, changed: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            hashes: HashCache::open(data.join("hashes")),
            aside: SetAside::open(data.join("aside")),
            results: Mutex::default(),
            starting: Mutex::default(),
            next: AtomicU64::new(1),
            changed: Box::new(changed),
        }
    }

    /// For a server that is forgotten: what was found on it, and its search if it is running.
    /// Gives the number of that job.
    pub fn forget_locations(&self, locations: &[&str]) -> Option<u64> {
        locations.iter().for_each(|l| self.hashes.remove(l));
        let mut results = lock(&self.results);
        let is_there = |r: &mut Results| r.params.places.iter().any(|p| locations.contains(&p.location.as_str()));
        let gone = results.take_if(is_there)?;
        drop(results);
        (self.changed)();
        Some(gone.job)
    }
}

fn outdated() -> Error {
    Error::new(ErrorCode::NotFound, "these results were replaced")
}

impl Results {
    /// Sorts what was found into pairs of folders.
    fn arrange(&mut self, core: &Core) {
        let start = Instant::now();
        self.order = (0..self.groups.len() as u32).collect();
        self.order.sort_by_key(|&g| (Reverse(self.groups[g as usize].excess()), g));
        let mut pairs = pairs_of(&self.groups);
        self.more_pairs = pairs.len().saturating_sub(PAIRS_SHOWN);
        pairs.truncate(PAIRS_SHOWN);
        let counts = self.count(core, &pairs);
        self.matches.clear();
        self.pairs = pairs
            .into_iter()
            .map(|p| {
                let next = self.numbers.len() as u32;
                let id = *self.numbers.entry(p.key).or_insert(next);
                let program = looks_like_program(&p.a.path) || looks_like_program(&p.b.path);
                let rows = p.matches.len();
                self.matches.insert(id, p.matches);
                DuplicatePair {
                    id,
                    files: p.files,
                    bytes: p.bytes,
                    files_in_a: counts.get(&p.a).map(|c| c.0),
                    files_in_b: counts.get(&p.b).map(|c| c.0),
                    all_in_a: counts.get(&p.a).map(|c| c.1),
                    all_in_b: counts.get(&p.b).map(|c| c.1),
                    rows,
                    program,
                    across_disks: self.disks.get(&p.a.location) != self.disks.get(&p.b.location),
                    a: p.a,
                    b: p.b,
                }
            })
            .collect();
        self.arranged = Instant::now();
        self.cost = start.elapsed();
    }

    /// Files that the search looks at, and all files, in the folders of these pairs.
    fn count(&self, core: &Core, pairs: &[Pair]) -> HashMap<Side, (u64, u64)> {
        let mut folders: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for side in pairs.iter().flat_map(|p| [&p.a, &p.b]) {
            folders.entry(&side.location).or_default().insert(&side.path);
        }
        let mut counts = HashMap::new();
        for (location, folders) in folders {
            let (Some(scan), Some(volume)) = (core.scan(location), self.volumes.get(location)) else { continue };
            let folders: Vec<RelPath> = folders.into_iter().filter_map(|f| RelPath::parse(f).ok()).collect();
            let tree = read(&scan.tree);
            let found = dups::count_files(&**volume, &tree, &folders, self.params.min_size);
            for (folder, count) in folders.into_iter().zip(found) {
                if let (Some(count), Some(all)) = (count, tree.lookup(&folder)) {
                    let count = (count, all.files);
                    counts.insert(Side { location: location.to_owned(), path: folder.into() }, count);
                }
            }
        }
        counts
    }

    fn group(&self, id: u32) -> Result<&Group> {
        self.groups.get(id as usize).ok_or_else(outdated)
    }

    /// As many of these groups as can be drawn at once, at least one.
    fn shown(&self, ids: impl Iterator<Item = u32>) -> Vec<DuplicateGroup> {
        let mut room = COPIES_IN_PAGE;
        let mut shown = Vec::new();
        for id in ids {
            let g = &self.groups[id as usize];
            let copies: Vec<FileCopy> = g.copies.iter().take(COPIES_SHOWN).cloned().collect();
            if copies.len() > room && !shown.is_empty() {
                break;
            }
            room = room.saturating_sub(copies.len());
            shown.push(DuplicateGroup { id, size: g.size, count: g.copies.len(), copies });
        }
        shown
    }

    /// What to move, with for each file the copy that stays. Every group keeps at least one.
    fn resolve(&self, request: &SetAsideRequest) -> Result<(Vec<Move>, SetAsidePlan)> {
        let (SetAsideRequest::Pair { search, .. } | SetAsideRequest::Groups { search, .. }) = request;
        if *search != self.search {
            return Err(outdated());
        }
        // For each group: the copies to remove, and the one that was shown next to it.
        let mut removals: BTreeMap<u32, BTreeMap<u32, Option<u32>>> = BTreeMap::new();
        match request {
            SetAsideRequest::Pair { pair, side, .. } => {
                for &(group, a, b) in self.matches.get(pair).ok_or_else(outdated)? {
                    let (remove, keep) = if *side == PairSide::A { (a, b) } else { (b, a) };
                    removals.entry(group).or_default().entry(remove).or_insert(Some(keep));
                }
            }
            SetAsideRequest::Groups { groups, .. } => {
                for g in groups {
                    removals.entry(g.id).or_default().extend(g.remove.iter().map(|&copy| (copy, None)));
                }
            }
        }
        let (mut moves, mut plan) = (Vec::new(), SetAsidePlan::default());
        for (id, mut removed) in removals {
            let group = self.group(id)?;
            let count = group.copies.len() as u32;
            if removed.keys().any(|&copy| copy >= count) {
                return Err(outdated());
            }
            if removed.len() as u32 == count {
                removed.pop_first();
                plan.kept += 1;
            }
            let disk = |copy: u32| self.disks.get(&group.copies[copy as usize].location);
            let staying: Vec<u32> = (0..count).filter(|copy| !removed.contains_key(copy)).collect();
            for (&remove, &shown) in &removed {
                let near = || staying.iter().copied().find(|&k| disk(k) == disk(remove));
                let keep = shown.filter(|k| staying.contains(k)).or_else(near).unwrap_or(staying[0]);
                let [remove_copy, keep_copy] = [remove, keep].map(|copy| group.copies[copy as usize].clone());
                plan.files += 1;
                plan.bytes = plan.bytes.saturating_add(group.size);
                plan.program |= looks_like_program(&remove_copy.path);
                plan.across_disks |= disk(remove) != disk(keep);
                moves.push(Move { size: group.size, remove: remove_copy, keep: keep_copy });
            }
        }
        Ok((moves, plan))
    }

    /// Forgets copies that are not in place any more.
    fn forget(&mut self, moved: &[FileCopy]) {
        let gone: HashSet<(&str, &str)> = moved.iter().map(|c| (c.location.as_str(), c.path.as_str())).collect();
        for group in &mut self.groups {
            group.copies.retain(|c| !gone.contains(&(c.location.as_str(), c.path.as_str())));
        }
        self.groups.retain(|g| g.copies.len() > 1);
        self.numbers.clear();
    }
}

impl Core {
    fn with_results<T>(&self, search: u64, ask: impl FnOnce(&Results) -> Result<T>) -> Result<T> {
        let results = lock(&self.duplicates.results);
        ask(results.as_ref().filter(|r| r.search == search).ok_or_else(outdated)?)
    }

    pub fn duplicates(&self) -> Option<DuplicateResults> {
        let results = lock(&self.duplicates.results);
        let r = results.as_ref()?;
        Some(DuplicateResults {
            params: r.params.clone(),
            search: r.search,
            job: r.job,
            state: r.state,
            // Those that are arranged, to agree with the rest.
            groups: r.order.len(),
            files: r.order.iter().map(|&g| r.groups[g as usize].copies.len() as u64).sum(),
            excess: r.order.iter().fold(0, |sum, &g| sum.saturating_add(r.groups[g as usize].excess())),
            pairs: r.pairs.clone(),
            more_pairs: r.more_pairs,
            unpaired: r.order.iter().filter(|&&g| !has_pairs(&r.groups[g as usize])).count(),
            same_file: r.same_file,
            top: r.shown(r.order.iter().copied().take(GROUPS_SHOWN)),
        })
    }

    pub fn duplicate_groups(&self, search: u64, from: usize, count: usize) -> Result<Vec<DuplicateGroup>> {
        self.with_results(search, |r| Ok(r.shown(r.order.iter().skip(from).take(count.min(PAGE)).copied())))
    }

    pub fn pair_files(&self, search: u64, pair: u32, from: usize, count: usize) -> Result<Vec<MatchedFile>> {
        self.with_results(search, |r| {
            let matches = r.matches.get(&pair).ok_or_else(outdated)?;
            let file = |&(id, a, b): &(u32, u32, u32)| {
                let g = &r.groups[id as usize];
                let copy = |i: u32| g.copies[i as usize].clone();
                MatchedFile { group: id, size: g.size, a: copy(a), b: copy(b) }
            };
            Ok(matches.iter().skip(from).take(count.min(PAGE)).map(file).collect())
        })
    }

    pub fn plan_set_aside(&self, request: &SetAsideRequest) -> Result<SetAsidePlan> {
        let results = lock(&self.duplicates.results);
        Ok(results.as_ref().ok_or_else(outdated)?.resolve(request)?.1)
    }

    /// Runs one of the `EXCLUSIVE` jobs.
    fn start_alone(
        self: &Arc<Self>,
        kind: JobKind,
        title: String,
        location: String,
        work: impl FnOnce(&Arc<Core>, &JobContext) -> Result<Output> + Send + 'static,
    ) -> Result<u64> {
        if self.jobs.is_running(&EXCLUSIVE) {
            return Err(Error::new(ErrorCode::Busy, "a search or a change of its results is running"));
        }
        let core = self.clone();
        Ok(self.jobs.start(kind, title, location, move |job| work(&core, job)))
    }

    /// Which disk each location is on.
    fn disks(&self) -> HashMap<String, String> {
        let shares = self.servers.list().into_iter().flat_map(|s| s.shares);
        let all = self.local_locations().into_iter().chain(shares);
        all.map(|l| (l.id.clone(), l.space_group.unwrap_or(l.id))).collect()
    }

    pub fn start_duplicates(self: &Arc<Self>, params: DuplicateParams) -> Result<u64> {
        let first = params.places.first().ok_or_else(|| Error::new(ErrorCode::NotFound, "nowhere to search"))?;
        let mut title = first.path.file_name().unwrap_or(title_of(&first.location).as_str()).to_owned();
        if params.places.len() > 1 {
            title = format!("{title} (+{})", params.places.len() - 1);
        }
        if !params.places.iter().any(|p| is_searched(&p.path)) {
            return Err(Error::new(ErrorCode::Unsupported, "duplicates are not searched there").at(&first.path));
        }
        // First: it forgets the disks that were unplugged.
        let mut disks = self.disks();
        let mut volumes: HashMap<String, Arc<dyn Volume>> = HashMap::new();
        for place in &params.places {
            if !volumes.contains_key(&place.location) {
                volumes.insert(place.location.clone(), self.volume(&place.location)?);
            }
        }
        for location in volumes.keys() {
            disks.entry(location.clone()).or_insert_with(|| location.clone());
        }
        let location = first.location.clone();
        let search = self.duplicates.next.fetch_add(1, Relaxed);
        let _starting = lock(&self.duplicates.starting);
        // Until its results are there, below, the job waits.
        let mut results = lock(&self.duplicates.results);
        let asked = params.clone();
        let (of_job, volumes_shown) = (disks.clone(), volumes.clone());
        let of_volumes: Vec<String> = volumes.keys().cloned().collect();
        let job = self.start_alone(JobKind::Duplicates, title, location, move |core, job| {
            let found = core.search(search, &asked, &volumes, &of_job, job);
            {
                let mut results = lock(&core.duplicates.results);
                if let Some(r) = results.as_mut().filter(|r| r.search == search) {
                    r.same_file = found.as_ref().map_or(0, |f| f.same_file);
                    r.state = if found.is_ok() { SearchState::Complete } else { SearchState::Stopped };
                    r.arrange(core);
                }
            }
            (core.duplicates.changed)();
            // Written once more by a search that was running when its server was forgotten.
            for location in of_volumes.iter().filter(|l| !l.starts_with("local:") && !core.servers.knows(l)) {
                core.duplicates.hashes.remove(location);
            }
            let found = found?;
            let report =
                OpReport { files: found.files, bytes: found.excess, skipped: found.skipped, unmeasured: false };
            Ok(Output { report: Some(report), archive: None })
        })?;
        *results = Some(Results {
            params,
            search,
            job,
            state: SearchState::Running,
            groups: Vec::new(),
            order: Vec::new(),
            pairs: Vec::new(),
            matches: HashMap::new(),
            more_pairs: 0,
            same_file: 0,
            numbers: HashMap::new(),
            disks,
            volumes: volumes_shown,
            arranged: Instant::now(),
            cost: Duration::ZERO,
        });
        drop(results);
        (self.duplicates.changed)();
        Ok(job)
    }

    fn search(
        self: &Arc<Self>,
        search: u64,
        params: &DuplicateParams,
        volumes: &HashMap<String, Arc<dyn Volume>>,
        disks: &HashMap<String, String>,
        job: &JobContext,
    ) -> Result<Found> {
        // Starting before the results are in place would lose them.
        drop(lock(&self.duplicates.results));
        for location in volumes.keys() {
            let is_fit = self.scan(location).is_some_and(|scan| {
                let tree = read(&scan.tree);
                tree.has_sizes() && now_ms() - tree.info().finished_at < SCAN_AGE_MS
            });
            if !is_fit {
                job.task.set_current(title_of(location));
                self.jobs.wait(self.start_scan(location)?, &job.task)?;
            }
        }
        for place in &params.places {
            // Created since the scan.
            let is_new = self.scan(&place.location).is_some_and(|s| read(&s.tree).lookup(&place.path).is_none());
            if is_new && let Some(parent) = place.path.parent() {
                let name = place.path.file_name().map(str::to_owned);
                self.refresh_above(&place.location, parent, name, &job.task);
            }
        }
        let options = Params { min_size: params.min_size, across: params.across };
        let candidates = {
            let absent = |l: &str| Error::new(ErrorCode::NotFound, "not scanned").at(l);
            let scans = params.places.iter().map(|p| self.scan(&p.location).ok_or_else(|| absent(&p.location)));
            let scans = scans.collect::<Result<Vec<_>>>()?;
            // One lock for each tree: a second one could wait for ever behind a writer.
            let mut trees = HashMap::new();
            for (place, scan) in params.places.iter().zip(&scans) {
                let tree = trees.entry(place.location.as_str()).or_insert_with(|| read(&scan.tree));
                if !tree.is_read(&place.path) {
                    // Also a folder where another disk is mounted: that disk has its own place.
                    return Err(Error::new(ErrorCode::NotFound, "this folder could not be scanned").at(&place.path));
                }
            }
            let sources = params.places.iter().map(|place| Source {
                location: place.location.clone(),
                volume: &*volumes[&place.location],
                disk: disks[&place.location].clone(),
                tree: &trees[place.location.as_str()],
                folder: place.path.clone(),
            });
            Candidates::new(&sources.collect::<Vec<_>>(), options)
        };
        let place =
            |(id, v): (&String, &Arc<dyn Volume>)| (id.clone(), Place { volume: v.clone(), disk: disks[id].clone() });
        let places = volumes.iter().map(place).collect();
        // Dropped at the end of the search, whatever its end is.
        let (end, ended) = mpsc::channel::<()>();
        std::thread::scope(|s| {
            s.spawn(move || {
                while ended.recv_timeout(TICK) == Err(RecvTimeoutError::Timeout) {
                    self.show_progress(search);
                }
            });
            let _end = end;
            dups::search(&candidates, &places, &self.duplicates.hashes, &job.task, &|group| {
                let mut results = lock(&self.duplicates.results);
                if let Some(r) = results.as_mut().filter(|r| r.search == search) {
                    r.groups.push(group);
                }
            })
        })
    }

    /// Shows the groups that were found since the last time.
    fn show_progress(&self, search: u64) {
        let mut results = lock(&self.duplicates.results);
        let Some(r) = results.as_mut().filter(|r| r.search == search) else { return };
        let is_time = r.order.is_empty() || r.arranged.elapsed() > REFRESH.max(r.cost * 20);
        if r.groups.len() > r.order.len() && is_time {
            r.arrange(self);
            drop(results);
            (self.duplicates.changed)();
        }
    }

    pub fn set_aside(self: &Arc<Self>, request: &SetAsideRequest) -> Result<u64> {
        let _starting = lock(&self.duplicates.starting);
        let moves = {
            let results = lock(&self.duplicates.results);
            let results = results.as_ref().ok_or_else(outdated)?;
            if results.state == SearchState::Running {
                return Err(Error::new(ErrorCode::Busy, "the search is not over"));
            }
            results.resolve(request)?.0
        };
        let first = moves.first().ok_or_else(|| Error::new(ErrorCode::NotFound, "nothing to set aside"))?;
        let name = first.remove.path.rsplit('/').next().unwrap_or_default();
        let title = if moves.len() > 1 { format!("{name} (+{})", moves.len() - 1) } else { name.to_owned() };
        self.start_alone(JobKind::SetAside, title, first.remove.location.clone(), move |core, job| {
            let now = now_ms();
            let open = |location: &str| core.volume(location);
            let done = core.duplicates.aside.set_aside(&open, &moves, now, &dups::stamp(now), &job.task);
            if let Some(r) = lock(&core.duplicates.results).as_mut().filter(|_| !done.moved.is_empty()) {
                r.forget(&done.moved);
                r.search = core.duplicates.next.fetch_add(1, Relaxed);
                r.arrange(core);
            }
            (core.duplicates.changed)();
            let output = core.end_aside(done);
            // Now that the scan is up to date, for the number of files in each folder.
            if let Some(r) = lock(&core.duplicates.results).as_mut() {
                r.arrange(core);
            }
            (core.duplicates.changed)();
            output
        })
    }

    pub fn aside_batches(&self) -> Vec<Batch> {
        self.duplicates.aside.batches()
    }

    pub fn aside_files(&self, id: &str, from: usize, count: usize) -> Result<Vec<AsideFile>> {
        let files = self.duplicates.aside.files(id, from, count.min(PAGE))?;
        Ok(files.into_iter().map(|(path, size)| AsideFile { path, size }).collect())
    }

    pub fn restore_aside(self: &Arc<Self>, id: String) -> Result<u64> {
        self.start_on_batch(JobKind::RestoreAside, id, |aside, open, id, job| aside.restore(open, id, &job.task))
    }

    pub fn empty_aside(self: &Arc<Self>, id: String) -> Result<u64> {
        self.start_on_batch(JobKind::EmptyAside, id, |aside, open, id, job| aside.empty(open, id, &job.task))
    }

    pub fn forget_aside(&self, id: &str) -> Result<()> {
        self.duplicates.aside.forget(id)
    }

    fn start_on_batch(
        self: &Arc<Self>,
        kind: JobKind,
        id: String,
        work: fn(&SetAside, dups::Open, &str, &JobContext) -> Outcome,
    ) -> Result<u64> {
        let _starting = lock(&self.duplicates.starting);
        let batches = self.aside_batches();
        let unknown = || Error::new(ErrorCode::NotFound, "unknown batch").at(&id);
        let batch = batches.into_iter().find(|b| b.id == id).ok_or_else(unknown)?;
        // To tell now, and not in a job, that the disk is not there.
        self.volume(&batch.location)?.stat(&RelPath::parse(&batch.folder)?)?;
        self.start_alone(kind, batch.folder, batch.location, move |core, job| {
            let done = work(&core.duplicates.aside, &|location| core.volume(location), &id, job);
            core.end_aside(done)
        })
    }

    /// Brings the scan up to date for a folder that it may not know yet: then the first one above
    /// that it knows is read. The folder of what is aside is always read whole.
    fn refresh_above(&self, location: &str, mut dir: RelPath, mut name: Option<String>, task: &Task) -> bool {
        let is_known = |d: &RelPath| self.scan(location).is_none_or(|s| read(&s.tree).names(d).is_some());
        while dir.file_name() == Some(ASIDE_FOLDER) || !is_known(&dir) {
            let Some(parent) = dir.parent() else { break };
            name = dir.file_name().map(str::to_owned);
            dir = parent;
        }
        self.refresh(location, &dir, name.as_slice(), &task.child())
    }

    /// Also after a cancellation: what was done must be seen.
    fn end_aside(self: &Arc<Self>, done: Outcome) -> Result<Output> {
        let mut touched: BTreeMap<(String, RelPath), BTreeSet<String>> = BTreeMap::new();
        for copy in &done.moved {
            let path = RelPath::parse(&copy.path)?;
            if let (Some(dir), Some(name)) = (path.parent(), path.file_name()) {
                touched.entry((copy.location.clone(), dir)).or_default().insert(name.to_owned());
            }
        }
        for (location, dir) in done.changed {
            touched.entry((location, dir)).or_default();
        }
        let mut silent = HashSet::new();
        for ((location, dir), names) in touched {
            if silent.contains(&location) {
                continue;
            }
            let names: Vec<String> = names.into_iter().collect();
            let answers = if names.is_empty() {
                self.refresh_above(&location, dir, None, &Task::new())
            } else {
                self.refresh(&location, &dir, &names, &Task::new())
            };
            if !answers {
                silent.insert(location);
            }
        }
        self.refresh_spaces();
        match done.error {
            Some(e) => Err(e),
            None => Ok(Output { report: Some(done.report), archive: None }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results(groups: Vec<Group>) -> Results {
        let pairs = pairs_of(&groups);
        Results {
            params: DuplicateParams { places: Vec::new(), min_size: 1, across: false },
            search: 3,
            job: 1,
            state: SearchState::Complete,
            order: Vec::new(),
            pairs: Vec::new(),
            matches: pairs.into_iter().enumerate().map(|(i, p)| (i as u32, p.matches)).collect(),
            more_pairs: 0,
            same_file: 0,
            numbers: HashMap::new(),
            disks: HashMap::from([("one".into(), "disk1".into()), ("two".into(), "disk2".into())]),
            volumes: HashMap::new(),
            arranged: Instant::now(),
            cost: Duration::ZERO,
            groups,
        }
    }
    fn group(size: u64, copies: &[(&str, &str)]) -> Group {
        let copy = |(location, path): &(&str, &str)| FileCopy {
            location: (*location).into(),
            path: (*path).into(),
            modified: None,
        };
        Group { size, copies: copies.iter().map(copy).collect() }
    }

    #[test]
    fn at_least_one_copy_stays() {
        let r = results(vec![group(5, &[("one", "d/a"), ("one", "d/a1"), ("one", "d/a2"), ("two", "x")])]);
        let ask = |json: &str| {
            let (moves, plan) = r.resolve(&serde_json::from_str(json).unwrap())?;
            let moves: Vec<_> = moves.into_iter().map(|m| (m.remove.path, m.keep.path)).collect();
            Ok::<_, Error>((moves, plan))
        };
        let s = |list: &[(&str, &str)]| list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();

        // Copies side by side: the last ones go, and all rely on one that stays.
        let pair = r.matches.iter().find(|(_, m)| m.contains(&(0, 0, 1))).unwrap().0;
        let (moves, plan) = ask(&format!(r#"{{"search":3,"pair":{pair},"side":"b"}}"#)).unwrap();
        assert_eq!(moves, s(&[("d/a1", "d/a"), ("d/a2", "d/a")]));
        assert_eq!(plan, SetAsidePlan { files: 2, bytes: 10, ..Default::default() });

        let (moves, plan) = ask(r#"{"search":3,"groups":[{"id":0,"remove":[0,1,2,3]}]}"#).unwrap();
        assert_eq!(moves, s(&[("d/a1", "d/a"), ("d/a2", "d/a"), ("x", "d/a")]));
        assert_eq!(plan, SetAsidePlan { files: 3, bytes: 15, kept: 1, across_disks: true, ..Default::default() });

        for stale in [
            r#"{"search":2,"groups":[]}"#,
            r#"{"search":3,"groups":[{"id":0,"remove":[4]}]}"#,
            r#"{"search":3,"groups":[{"id":1,"remove":[0]}]}"#,
            r#"{"search":3,"pair":99,"side":"a"}"#,
        ] {
            assert_eq!(ask(stale).unwrap_err().code, ErrorCode::NotFound);
        }
    }
}
