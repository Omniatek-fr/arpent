use crate::{Error, Result};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};

/// Progress and cancellation of a long operation. Cheap to clone and to update from
/// several threads; whoever shows it polls [`Task::progress`].
#[derive(Clone, Default)]
pub struct Task(Arc<Inner>);

#[derive(Default)]
struct Inner {
    parent: Option<Task>,
    cancelled: AtomicBool,
    bytes_done: AtomicU64,
    bytes_total: AtomicU64,
    files_done: AtomicU64,
    files_total: AtomicU64,
    current: Mutex<String>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub bytes_done: u64,
    /// 0 while unknown.
    pub bytes_total: u64,
    pub files_done: u64,
    pub files_total: u64,
    pub current: String,
}

impl Task {
    pub fn new() -> Self {
        Self::default()
    }
    /// Cancelled with this one, but with its own counters.
    pub fn child(&self) -> Self {
        Self(Arc::new(Inner { parent: Some(self.clone()), ..Default::default() }))
    }
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Relaxed) || self.0.parent.as_ref().is_some_and(Task::is_cancelled)
    }
    /// To call between two blocks and two files.
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() { Err(Error::cancelled()) } else { Ok(()) }
    }
    pub fn set_total(&self, bytes: u64, files: u64) {
        self.0.bytes_total.store(bytes, Relaxed);
        self.0.files_total.store(files, Relaxed);
    }
    /// For work that turned out useless.
    pub fn lower_total(&self, bytes: u64) {
        // Never below 0: the caller only takes away what it announced.
        self.0.bytes_total.fetch_sub(bytes, Relaxed);
    }
    pub fn add_bytes(&self, n: u64) {
        self.0.bytes_done.fetch_add(n, Relaxed);
    }
    pub fn add_files(&self, n: u64) {
        self.0.files_done.fetch_add(n, Relaxed);
    }
    pub fn set_current(&self, what: impl Into<String>) {
        *self.0.current.lock().unwrap_or_else(|e| e.into_inner()) = what.into();
    }
    pub fn progress(&self) -> Progress {
        Progress {
            bytes_done: self.0.bytes_done.load(Relaxed),
            bytes_total: self.0.bytes_total.load(Relaxed),
            files_done: self.0.files_done.load(Relaxed),
            files_total: self.0.files_total.load(Relaxed),
            current: self.0.current.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        }
    }
}
