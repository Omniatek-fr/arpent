use super::{Manifest, ManifestFile, walk};
use crate::{Entry, EntryKind, Error, ErrorCode, RelPath, Result, Task, Volume};
use std::{collections::HashSet, sync::atomic::Ordering::Relaxed};

/// Deletes the folder an archive was made from, if it is still exactly what was archived.
///
/// Nothing at all is deleted when the archive is incomplete (`Unsupported`), gone
/// (`NotFound`) or of another size (`VerificationFailed`), or when anything changed in the
/// folder (`SourceChanged`).
///
/// With the trash, the folder goes there in one piece. If the trash is not possible any more,
/// the error is `Unsupported`: the folder is never deleted for good instead.
///
/// Without the trash, each file is checked again just before it is deleted, and only what
/// the manifest lists is deleted. Whatever stops this after it began, the error is
/// `PartlyDeleted`, and calling again with the same manifest goes on: what is missing is then
/// accepted, what is new or changed is still refused (`PartlyDeletedChanged`).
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
    if to_trash && !vol.can_trash(dir) {
        return Err(Error::new(ErrorCode::NoTrash, "this folder cannot go to the trash").at(dir));
    }
    let bytes = manifest.files.iter().map(|f| f.size).sum();
    task.set_total(bytes, manifest.files.len() as u64);
    let mut deleted = 0;
    let result = check_archive(vol, archive, manifest).and_then(|()| {
        if !check_source(vol, dir, manifest, &mut deleted, task)? {
            return Ok(());
        }
        // The check can take long on a share.
        check_archive(vol, archive, manifest)?;
        task.check()?;
        if to_trash {
            vol.trash(dir)?;
            task.add_bytes(bytes);
            task.add_files(manifest.files.len() as u64);
            return Ok(());
        }
        delete_all(vol, manifest, &mut deleted, task)
    });
    result.map_err(|e| {
        // Without its archive, nothing can be said about what is missing.
        let no_archive = e.path.as_deref() == Some(archive.as_str())
            && matches!(e.code, ErrorCode::NotFound | ErrorCode::VerificationFailed);
        if !started(manifest) || no_archive {
            return e;
        }
        let what = match deleted {
            0 => "a part of the folder may be deleted".to_owned(),
            n => format!("{n} of {} files are deleted", manifest.files.len()),
        };
        let detail = format!("{what}, all of it is in the archive; stopped by {:?}: {}", e.code, e.detail);
        let code = match e.code {
            ErrorCode::SourceChanged => ErrorCode::PartlyDeletedChanged,
            _ => ErrorCode::PartlyDeleted,
        };
        Error { code, detail, path: e.path }.at(dir)
    })
}

fn started(manifest: &Manifest) -> bool {
    manifest.deletion_started.load(Relaxed)
}

fn delete_all(vol: &dyn Volume, manifest: &Manifest, deleted: &mut usize, task: &Task) -> Result<()> {
    for file in &manifest.files {
        task.check()?;
        task.set_current(file.path.as_str());
        match vol.stat(&file.path) {
            Ok(now) if is_same(&now, file) => {
                remove(vol, manifest, &file.path, || vol.remove_file(&file.path))?;
                *deleted += 1;
            }
            Err(e) if e.code == ErrorCode::NotFound && started(manifest) => {}
            Err(e) if e.code != ErrorCode::NotFound => return Err(e),
            _ => return Err(changed(&file.path)),
        }
        task.add_bytes(file.size);
        task.add_files(1);
    }
    // Folders are listed before what they contain, so backwards is from the deepest.
    let mut left = None;
    for folder in manifest.folders.iter().rev() {
        task.check()?;
        match remove(vol, manifest, folder, || vol.remove_dir(folder)) {
            Err(e) if walk::is_fatal(&e) => return Err(e.at(folder)),
            Err(e) => drop(left.get_or_insert(e.at(folder))),
            Ok(()) => {}
        }
    }
    left.map_or(Ok(()), Err)
}

/// The deletion counts as started before the first answer, which can be lost although the
/// server did the work. It did not start if the item is still there.
fn remove(vol: &dyn Volume, manifest: &Manifest, path: &RelPath, removal: impl FnOnce() -> Result<()>) -> Result<()> {
    let first = !manifest.deletion_started.swap(true, Relaxed);
    match removal() {
        Err(e) if e.code == ErrorCode::NotFound => Ok(()),
        Err(e) => {
            if first && vol.stat(path).is_ok() {
                manifest.deletion_started.store(false, Relaxed);
            }
            Err(e)
        }
        Ok(()) => Ok(()),
    }
}

fn check_archive(vol: &dyn Volume, archive: &RelPath, manifest: &Manifest) -> Result<()> {
    let entry = vol.stat(archive)?;
    if entry.kind != EntryKind::File || entry.size != manifest.archive_bytes {
        return Err(Error::new(ErrorCode::VerificationFailed, "this is not the archive that was verified").at(archive));
    }
    Ok(())
}

/// `false`: an earlier deletion already removed everything. Counts the files it removed.
fn check_source(
    vol: &dyn Volume,
    dir: &RelPath,
    manifest: &Manifest,
    deleted: &mut usize,
    task: &Task,
) -> Result<bool> {
    let resumed = started(manifest);
    let gone = |e: Error| if e.code == ErrorCode::NotFound { changed(dir) } else { e };
    match vol.stat(dir) {
        Ok(entry) if entry.kind == EntryKind::Dir => {}
        // The archive is beside the folder and was found: the disk is there.
        Err(e) if resumed && e.code == ErrorCode::NotFound => return Ok(false),
        Err(e) => return Err(gone(e)),
        Ok(_) => return Err(changed(dir)),
    }
    vol.check_own_ancestors(dir)?;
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
    if !resumed && (tree.folders.len() != folders.len() || tree.files.len() != files.len()) {
        return Err(changed(dir));
    }
    *deleted = files.len().saturating_sub(tree.files.len());
    // One request for each file, because sizes and times in a listing can be late (NTFS).
    for file in &manifest.files {
        task.check()?;
        match vol.stat(&file.path) {
            Ok(now) if is_same(&now, file) => {}
            Err(e) if resumed && e.code == ErrorCode::NotFound => {}
            Err(e) if e.code != ErrorCode::NotFound => return Err(e),
            _ => return Err(changed(&file.path)),
        }
    }
    Ok(true)
}

fn is_same(now: &Entry, file: &ManifestFile) -> bool {
    (now.kind, now.size, now.modified) == (EntryKind::File, file.size, file.modified)
}

fn changed(path: &RelPath) -> Error {
    Error::new(ErrorCode::SourceChanged, "changed since the archive was made").at(path)
}
