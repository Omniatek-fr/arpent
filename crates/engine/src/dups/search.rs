//! Same size, then same ends, then same content.
use super::{Group, HashCache};
use crate::{LocationId, RelPath, Result, Skipped, Task, Volume, scan::ScanTree};
use std::sync::Arc;

/// Where to search: a folder of a location that was scanned.
pub struct Place<'a> {
    pub location: LocationId,
    pub volume: Arc<dyn Volume>,
    pub tree: &'a ScanTree,
    pub folder: RelPath,
    /// Places with the same value are on the same disk.
    pub disk: String,
}

#[derive(Debug, Clone, Copy)]
pub struct Params {
    pub min_size: u64,
    /// Also compare files that are on different disks.
    pub across: bool,
}

/// End of a search. The groups were given one by one.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub groups: u64,
    pub files: u64,
    pub excess: u64,
    pub skipped: Vec<Skipped>,
}

/// Calls `on_group` for each group as soon as it is certain, from any thread. The groups with
/// the most to gain are read first.
///
/// Progress: the bytes are those to read in the worst case; those that turn out useless are
/// removed from the total. After a cancellation, what was read is in `cache`: a new search
/// does not read it again.
pub fn search(
    places: &[Place<'_>],
    params: Params,
    cache: &HashCache,
    task: &Task,
    on_group: &(dyn Fn(Group) + Sync),
) -> Result<Found> {
    let _ = (places, params, cache, task, on_group);
    todo!()
}
