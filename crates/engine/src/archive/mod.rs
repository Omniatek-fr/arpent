//! Turns a folder into an archive that was read back and compared with the source.
//!
//! The archive is written next to the folder under a temporary name, reopened, fully
//! decompressed and compared with what was read from the source. Only then does it take
//! its name. Whatever fails before that point, the temporary file is removed and the
//! source is untouched.
mod delete;
mod sevenz;
mod stream;
mod verify;
mod walk;
mod write;
mod zip;

#[cfg(test)]
mod tests;

use crate::{EntryKind, Error, ErrorCode, RelPath, Result, Skipped, Task, Volume, path::check_new_name};
use serde::{Deserialize, Serialize};
use std::{
    hash::{BuildHasher, Hasher},
    sync::{Arc, atomic::AtomicBool},
};

pub use delete::delete_source;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArchiveFormat {
    Zip,
    SevenZ,
}

impl ArchiveFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZ => "7z",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    /// Reading the folder and writing the archive.
    Working,
    /// Reading the archive back and comparing.
    Verifying,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivePlan {
    pub files: u64,
    pub bytes: u64,
    pub free: u64,
    /// False: the free space may be too small. Counts as if nothing could be compressed.
    pub fits: bool,
    /// Share (0 to 1) of the bytes in types that are already compressed.
    pub already_compressed: f64,
    pub suggested_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveReport {
    pub archive: RelPath,
    pub files: u64,
    pub source_bytes: u64,
    pub archive_bytes: u64,
    pub skipped: Vec<Skipped>,
    /// Everything is in the archive: the source may be given to [`delete_source`].
    pub can_delete_source: bool,
}

#[derive(Debug, Clone)]
pub struct ArchiveOutcome {
    pub report: ArchiveReport,
    pub manifest: Manifest,
}

/// What the archive holds, as it was when it was read. Paths are those of the volume.
#[derive(Debug, Clone)]
pub struct Manifest {
    pub source: RelPath,
    pub files: Vec<ManifestFile>,
    /// The source itself first, and every folder before what it contains.
    pub folders: Vec<RelPath>,
    pub archive_bytes: u64,
    /// False when something in the folder could not be archived.
    pub complete: bool,
    /// [`delete_source`] removed something, or may have: what is missing in the source is in
    /// the archive. Shared by all the copies of the manifest.
    pub deletion_started: Arc<AtomicBool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ManifestFile {
    pub path: RelPath,
    pub size: u64,
    /// Milliseconds since 1970-01-01 UTC, as told by the storage.
    pub modified: Option<i64>,
    pub blake3: [u8; 32],
}

/// Measures a folder before archiving it.
pub fn plan(vol: &dyn Volume, dir: &RelPath, format: ArchiveFormat, task: &Task) -> Result<ArchivePlan> {
    let (parent, folder) = parent_and_name(dir)?;
    let tree = walk::walk(vol, dir, task)?;
    let (mut bytes, mut compressed, mut overhead) = (0u64, 0u64, 0u64);
    for file in &tree.files {
        bytes += file.size;
        if walk::is_compressed(&file.path) {
            compressed += file.size;
        }
        overhead += entry_overhead(&file.path);
    }
    overhead += tree.folders.iter().map(|(path, _)| entry_overhead(path)).sum::<u64>();
    // Data that does not compress grows a little: a few bytes for each block.
    overhead += bytes / 1024;
    let free = vol.space()?.free;
    Ok(ArchivePlan {
        files: tree.files.len() as u64,
        bytes,
        free,
        fits: free >= bytes.saturating_add(overhead),
        already_compressed: if bytes == 0 { 0.0 } else { compressed as f64 / bytes as f64 },
        suggested_name: suggest_name(vol, &parent, folder, format)?,
    })
}

/// Archives `dir` into a file called `name` in the parent folder of `dir`, on the same
/// volume, and reads it back.
///
/// What cannot be archived (links, special files, unreadable files, files that keep
/// changing) is listed in `skipped` and does not stop the operation.
///
/// Progress: `create` sets the totals itself. The total of bytes counts both phases, that
/// is twice the size of the folder, so the bar runs once from 0 to the end. Files are
/// counted while working only: `files_done` stays at its maximum while verifying.
pub fn create(
    vol: &dyn Volume,
    dir: &RelPath,
    name: &str,
    format: ArchiveFormat,
    task: &Task,
    on_phase: &dyn Fn(Phase),
) -> Result<ArchiveOutcome> {
    let (parent, _) = parent_and_name(dir)?;
    check_new_name(name, vol.windows_names())?;
    let target = parent.join(name)?;
    if vol.stat(dir)?.kind != EntryKind::Dir {
        return Err(Error::new(ErrorCode::Unsupported, "not a folder").at(dir));
    }
    vol.check_own_ancestors(dir)?;
    // The final rename never replaces either: this only avoids working for nothing.
    match vol.stat(&target) {
        Ok(_) => return Err(Error::new(ErrorCode::AlreadyExists, "this name is taken").at(target)),
        Err(e) if e.code == ErrorCode::NotFound => {}
        Err(e) => return Err(e),
    }

    on_phase(Phase::Working);
    let tree = walk::walk(vol, dir, task)?;
    let path = parent.join(&format!(".arpent-{:016x}.part", random()))?;
    let stream = vol.create_new(&path)?;
    let mut temp = TempFile { vol, path, armed: true };
    let packed = write::write(vol, stream, &parent, &tree, format, task).map_err(|e| e.at(&target))?;

    on_phase(Phase::Verifying);
    task.set_current(name);
    let archive_bytes = vol.stat(&temp.path)?.size;
    verify::verify(vol, &temp.path, archive_bytes, &parent, &tree, &packed.files, format, task)
        .map_err(|e| Error { path: Some(target.to_string()), ..e })?;
    task.check()?;
    vol.rename(&temp.path, &target)?;
    temp.armed = false;

    let mut skipped = tree.skipped;
    skipped.extend(packed.skipped);
    let complete = skipped.is_empty();
    Ok(ArchiveOutcome {
        report: ArchiveReport {
            archive: target,
            files: packed.files.len() as u64,
            source_bytes: packed.files.iter().map(|f| f.size).sum(),
            archive_bytes,
            skipped,
            can_delete_source: complete,
        },
        manifest: Manifest {
            source: dir.clone(),
            files: packed.files,
            folders: tree.folders.into_iter().map(|(path, _)| path).collect(),
            archive_bytes,
            complete,
            deletion_started: Arc::default(),
        },
    })
}

/// Removes the unfinished archive on every way out, except once it took its name.
struct TempFile<'a> {
    vol: &'a dyn Volume,
    path: RelPath,
    armed: bool,
}

impl Drop for TempFile<'_> {
    fn drop(&mut self) {
        if self.armed
            && let Err(e) = self.vol.remove_file(&self.path)
        {
            log::warn!("could not remove the unfinished archive: {e}");
        }
    }
}

fn parent_and_name(dir: &RelPath) -> Result<(RelPath, &str)> {
    match (dir.parent(), dir.file_name()) {
        (Some(parent), Some(name)) => Ok((parent, name)),
        _ => Err(Error::new(ErrorCode::Unsupported, "a whole volume cannot be archived next to itself")),
    }
}

/// The name of an entry in the archive: the path from the parent of the source, so that
/// the folder itself is the only top-level name.
fn entry_name<'a>(parent: &RelPath, path: &'a RelPath) -> &'a str {
    let skip = if parent.is_root() { 0 } else { parent.as_str().len() + 1 };
    path.as_str().get(skip..).unwrap_or_default()
}

/// Upper bound of the headers of one entry, in both formats.
fn entry_overhead(path: &RelPath) -> u64 {
    200 + 4 * path.as_str().len() as u64
}

fn suggest_name(vol: &dyn Volume, parent: &RelPath, folder: &str, format: ArchiveFormat) -> Result<String> {
    // Without case, as Windows and SMB compare names.
    let taken: std::collections::HashSet<String> =
        vol.list(parent)?.into_iter().map(|e| e.name.to_lowercase()).collect();
    let mut n = 1u64;
    loop {
        let end = match n {
            1 => format!(".{}", format.extension()),
            _ => format!(" ({n}).{}", format.extension()),
        };
        let mut stem = folder.len().min(255 - end.len());
        while !folder.is_char_boundary(stem) {
            stem -= 1;
        }
        let name = format!("{}{end}", &folder[..stem]);
        if !taken.contains(&name.to_lowercase()) {
            return Ok(name);
        }
        n += 1;
    }
}

fn random() -> u64 {
    std::hash::RandomState::new().build_hasher().finish()
}
