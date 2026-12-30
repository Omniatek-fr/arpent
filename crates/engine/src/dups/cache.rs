//! Hashes of the files already read, so that a search can stop and go on another day.
use crate::Result;
use std::path::PathBuf;

pub struct HashCache {
    _folder: PathBuf,
}

impl HashCache {
    /// One file per location in `folder`. Damaged files are ignored.
    pub fn open(folder: PathBuf) -> Self {
        Self { _folder: folder }
    }
    /// Writes what changed. Called at the end of a search, and from time to time.
    pub fn save(&self) -> Result<()> {
        todo!()
    }
    /// Forgets a location.
    pub fn remove(&self, _location: &str) {
        todo!()
    }
}
