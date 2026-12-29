use super::{Manifest, ManifestFile, walk};
use crate::{EntryKind, Error, ErrorCode, RelPath, Result, Task, Volume};
use std::collections::HashSet;

/// Deletes the folder an archive was made from, if it is still exactly what was archived.
///
/// Nothing at all is deleted when the archive is incomplete (`Unsupported`), gone
/// (`NotFound`) or of another size (`VerificationFailed`), or when anything changed in the
/// folder (`SourceChanged`).
///
/// Without the trash, each file is checked again just before it is deleted, and only what
/// the manifest lists is deleted. If something changes at that moment, the error is
/// `NotEmpty`: a part of the source is left, and all that was deleted is in the archive.
pub fn delete_source(
    vol: &dyn Volume,
    dir: &RelPath,
    archive: &RelPath,
    manifest: &Manifest,
    to_trash: bool,
    task: &Task,
) -> Result<()> {
    if !manifest.complete || manifest.source != *dir || dir.is_root() || archive.is_within(dir) {
        return Err(Error::new(ErrorCode::Unsupported, "the archive does not hold all of this folder").at(dir));
    }
    if to_trash && !vol.has_trash() {
        return Err(Error::new(ErrorCode::Unsupported, "no trash on this storage").at(dir));
    }
    let bytes = manifest.files.iter().map(|f| f.size).sum();
    task.set_total(bytes, manifest.files.len() as u64);
    check_archive(vol, archive, manifest)?;
    check_source(vol, dir, manifest, task)?;
    // The check can take long on a share.
    check_archive(vol, archive, manifest)?;
    task.check()?;

    if to_trash {
        vol.trash(dir)?;
        task.add_bytes(bytes);
        task.add_files(manifest.files.len() as u64);
        return Ok(());
    }

    for (deleted, file) in manifest.files.iter().enumerate() {
        task.check()?;
        task.set_current(file.path.as_str());
        if !is_unchanged(vol, file)? {
            return Err(match deleted {
                0 => changed(&file.path),
                _ => Error::new(ErrorCode::NotEmpty, "changed during the deletion, which stopped there").at(&file.path),
            });
        }
        vol.remove_file(&file.path)?;
        task.add_bytes(file.size);
        task.add_files(1);
    }
    // Folders are listed before what they contain, so backwards is from the deepest.
    let mut left = None;
    for folder in manifest.folders.iter().rev() {
        if let Err(e) = vol.remove_dir(folder) {
            left.get_or_insert(e.at(folder));
        }
    }
    left.map_or(Ok(()), Err)
}

fn check_archive(vol: &dyn Volume, archive: &RelPath, manifest: &Manifest) -> Result<()> {
    let entry = vol.stat(archive)?;
    if entry.kind != EntryKind::File || entry.size != manifest.archive_bytes {
        return Err(Error::new(ErrorCode::VerificationFailed, "this is not the archive that was verified").at(archive));
    }
    Ok(())
}

fn check_source(vol: &dyn Volume, dir: &RelPath, manifest: &Manifest, task: &Task) -> Result<()> {
    let gone = |e: Error| if e.code == ErrorCode::NotFound { changed(dir) } else { e };
    if vol.stat(dir).map_err(gone)?.kind != EntryKind::Dir {
        return Err(changed(dir));
    }
    let tree = walk::walk(vol, dir, task).map_err(gone)?;
    if let Some(new) = tree.skipped.into_iter().next() {
        return Err(Error::new(ErrorCode::SourceChanged, new.reason.detail).at(new.path));
    }
    let folders: HashSet<&RelPath> = manifest.folders.iter().collect();
    let files: HashSet<&RelPath> = manifest.files.iter().map(|f| &f.path).collect();
    let new_folder = tree.folders.iter().map(|(path, _)| path).find(|p| !folders.contains(p));
    let new_file = tree.files.iter().map(|f| &f.path).find(|p| !files.contains(p));
    if let Some(path) = new_folder.or(new_file) {
        return Err(changed(path));
    }
    if tree.folders.len() != folders.len() || tree.files.len() != files.len() {
        return Err(changed(dir));
    }
    // One request for each file, because sizes and times in a listing can be late (NTFS).
    for file in &manifest.files {
        task.check()?;
        if !is_unchanged(vol, file)? {
            return Err(changed(&file.path));
        }
    }
    Ok(())
}

fn is_unchanged(vol: &dyn Volume, file: &ManifestFile) -> Result<bool> {
    match vol.stat(&file.path) {
        Ok(now) => Ok((now.kind, now.size, now.modified) == (EntryKind::File, file.size, file.modified)),
        Err(e) if e.code == ErrorCode::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn changed(path: &RelPath) -> Error {
    Error::new(ErrorCode::SourceChanged, "changed since the archive was made: nothing was deleted").at(path)
}
