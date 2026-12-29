//! Measure, copy, move and delete, between any two volumes.
//!
//! Links are never followed. An item that cannot be handled is reported in `skipped` and
//! the operation goes on; only [`is_fatal`] errors stop it.
use crate::{Entry, EntryKind, Error, ErrorCode, RelPath, Result, Skipped, Task, Volume, fs::local::LocalVolume};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

mod delete;
mod transfer;

pub use delete::{DeleteMode, delete};
pub use transfer::{Conflict, copy, move_};

/// Content of a set of files and folders.
#[derive(Debug, Clone, Default)]
pub struct Measure {
    /// Everything that is not a folder, links included.
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub skipped: Vec<Skipped>,
}

/// What a copy or a move is going to meet.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferCheck {
    pub files: u64,
    pub bytes: u64,
    /// Names already present in the destination folder.
    pub conflicts: Vec<String>,
    pub free: u64,
    pub fits: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpReport {
    /// Items handled, folders excluded. A folder that was renamed or sent to the trash in
    /// one go counts for its content only if it was measured (trash), else for one.
    pub files: u64,
    pub bytes: u64,
    pub skipped: Vec<Skipped>,
    /// Whole folders were renamed without being measured: the figures say nothing.
    pub unmeasured: bool,
}

/// Counts what is under `paths`. Folders that cannot be read are in `skipped`.
pub fn measure(vol: &dyn Volume, paths: &[RelPath], task: &Task) -> Result<Measure> {
    let mut out = Measure::default();
    let mut dirs = Vec::new();
    for path in distinct(paths) {
        task.check()?;
        let entry = if path.is_root() { Ok(None) } else { vol.stat(&path).map(Some) };
        match entry {
            Ok(None) => dirs.push(path),
            Ok(Some(e)) if e.kind == EntryKind::Dir => dirs.push(path),
            Ok(Some(e)) => {
                out.files += 1;
                out.bytes += e.size;
            }
            Err(e) => absorb(&mut out.skipped, &path, e)?,
        }
    }
    while let Some(dir) = dirs.pop() {
        task.check()?;
        task.set_current(dir.as_str());
        out.dirs += 1;
        let entries = match vol.list(&dir) {
            Ok(l) => l,
            Err(e) => {
                absorb(&mut out.skipped, &dir, e)?;
                continue;
            }
        };
        for e in entries {
            if e.kind != EntryKind::Dir {
                out.files += 1;
                out.bytes += e.size;
                continue;
            }
            match child(&dir, &e) {
                Ok(path) => dirs.push(path),
                Err(s) => out.skipped.push(s),
            }
        }
    }
    Ok(out)
}

/// To call before [`copy`] (`moving` false) or [`move_`] (`moving` true).
///
/// A move inside one volume is a rename: it needs no space, and folders count for one
/// item without being read, because reading them could take longer than the move.
pub fn check_transfer(
    src: &dyn Volume,
    sources: &[RelPath],
    dst: &dyn Volume,
    dst_dir: &RelPath,
    same_volume: bool,
    moving: bool,
    task: &Task,
) -> Result<TransferCheck> {
    transfer::check_destination(src, sources, dst, dst_dir, same_volume)?;
    let sources = distinct(sources);
    let mut conflicts = Vec::new();
    for name in sources.iter().filter_map(|s| s.file_name()) {
        task.check()?;
        match dst.stat(&dst_dir.join(name)?) {
            Ok(_) => conflicts.push(name.to_owned()),
            Err(e) if is_fatal(e.code) => return Err(e),
            Err(_) => {}
        }
    }
    let renames = moving && same_volume;
    let (files, bytes) = if renames {
        let sizes = sources.iter().filter_map(|s| src.stat(s).ok()).map(|e| e.size);
        (sources.len() as u64, sizes.sum())
    } else {
        let m = measure(src, &sources, task)?;
        (m.files, m.bytes)
    };
    // Another disk may be mounted on the destination folder.
    let free = match dst.local_path(dst_dir) {
        Some(p) => LocalVolume::new(p).space()?.free,
        None => dst.space()?.free,
    };
    Ok(TransferCheck { files, bytes, conflicts, free, fits: renames || bytes <= free })
}

/// Errors after which going on with the next file makes no sense.
pub fn is_fatal(code: ErrorCode) -> bool {
    matches!(code, ErrorCode::NoSpace | ErrorCode::Unreachable | ErrorCode::ReadOnly | ErrorCode::Cancelled)
}

/// Records an error and lets the operation go on, unless it is fatal.
fn absorb(skipped: &mut Vec<Skipped>, path: &RelPath, e: Error) -> Result<()> {
    if is_fatal(e.code) {
        return Err(e);
    }
    skipped.push(Skipped { path: path.to_string(), reason: e });
    Ok(())
}

/// Path of an entry found in `dir`, or why it cannot be handled.
fn child(dir: &RelPath, e: &Entry) -> std::result::Result<RelPath, Skipped> {
    let path = if e.addressable {
        dir.join(&e.name)
    } else {
        Err(Error::new(ErrorCode::InvalidName, "the name is not valid Unicode"))
    };
    path.map_err(|reason| {
        let path = if dir.is_root() { e.name.clone() } else { format!("{dir}/{}", e.name) };
        Skipped { path, reason }
    })
}

/// Drops duplicates, and items that are inside another item of the list.
fn distinct(paths: &[RelPath]) -> Vec<RelPath> {
    let all: HashSet<&RelPath> = paths.iter().collect();
    let mut seen = HashSet::new();
    paths
        .iter()
        .filter(|p| !std::iter::successors(p.parent(), RelPath::parent).any(|a| all.contains(&a)) && seen.insert(*p))
        .cloned()
        .collect()
}

/// Leaves out what is inside a link followed by the server.
fn own(vol: &dyn Volume, paths: Vec<RelPath>, skipped: &mut Vec<Skipped>, task: &Task) -> Result<Vec<RelPath>> {
    let mut refusals: HashMap<RelPath, Option<Error>> = HashMap::new();
    let mut kept = Vec::with_capacity(paths.len());
    for path in paths {
        task.check()?;
        let parent = path.parent().unwrap_or_default();
        let refusal = refusals.entry(parent).or_insert_with_key(|dir| vol.check_own_ancestors(dir).err());
        match refusal.clone() {
            None => kept.push(path),
            Some(e) => absorb(skipped, &path, e)?,
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests;
