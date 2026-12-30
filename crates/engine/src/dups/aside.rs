//! Moving copies out of the way, inside their disk; putting them back; deleting them.
use super::Copy;
use crate::{LocationId, Result, Skipped, Task, Volume};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};

/// One copy to set aside, and the one that stays.
#[derive(Debug, Clone)]
pub struct Move {
    pub size: u64,
    pub hash: [u8; 32],
    pub remove: Copy,
    pub keep: Copy,
}

/// What was set aside in one go, on one location.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub id: String,
    pub location: LocationId,
    /// Folder that holds the files, in the location.
    pub folder: String,
    /// Milliseconds since 1970-01-01 UTC.
    pub at: i64,
    /// Files that are still aside.
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetAsideReport {
    pub files: u64,
    pub bytes: u64,
    pub skipped: Vec<Skipped>,
}

/// Gives the volume of a location, connecting if needed.
pub type Open<'a> = &'a (dyn Fn(&str) -> Result<Arc<dyn Volume>> + Sync);

/// The journals of what was set aside, in a folder of the application.
pub struct SetAside {
    _folder: PathBuf,
}

impl SetAside {
    pub fn open(folder: PathBuf) -> Self {
        Self { _folder: folder }
    }
    pub fn batches(&self) -> Vec<Batch> {
        todo!()
    }
    /// Files of a batch that are still aside: original path and size, `count` from `from`.
    pub fn files(&self, _id: &str, _from: usize, _count: usize) -> Result<Vec<(String, u64)>> {
        todo!()
    }
    /// Moves the copies into [`super::ASIDE_FOLDER`], on their own location. A file that
    /// changed, or whose kept copy is not there any more, stays and is reported.
    pub fn set_aside(&self, _open: Open, _moves: &[Move], _task: &Task) -> Result<SetAsideReport> {
        todo!()
    }
    /// Puts the files of a batch back where they were. Never replaces.
    pub fn restore(&self, _open: Open, _id: &str, _task: &Task) -> Result<SetAsideReport> {
        todo!()
    }
    /// Deletes for good the files of a batch, each one after reading it and its kept copy
    /// again and finding them equal.
    pub fn empty(&self, _open: Open, _id: &str, _task: &Task) -> Result<SetAsideReport> {
        todo!()
    }
}
