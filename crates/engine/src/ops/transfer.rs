//! Copy and move.
use super::{OpReport, absorb, child, distinct, measure, own};
use crate::{Entry, EntryKind, Error, ErrorCode, RelPath, Result, Task, Volume, path::check_new_name};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, hash_map::RandomState},
    hash::{BuildHasher, Hasher},
    io::{ErrorKind, Read, Write},
    path::PathBuf,
};

const BLOCK: usize = 1 << 20;

/// What to do when the name exists in the destination. Two folders with the same name are
/// merged and the choice applies to each file inside, except with `KeepBoth`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Conflict {
    Skip,
    /// The new item becomes `name (2).ext`.
    KeepBoth,
    Replace,
}

/// Copies `sources` into the folder `dst_dir`. `same_volume` tells that `src` and `dst`
/// are the same storage.
pub fn copy(
    src: &dyn Volume,
    sources: &[RelPath],
    dst: &dyn Volume,
    dst_dir: &RelPath,
    conflict: Conflict,
    same_volume: bool,
    task: &Task,
) -> Result<OpReport> {
    run(src, sources, dst, Place::new(dst_dir.clone(), conflict, Mode::Copy), same_volume, task)
}

/// Moves `sources` into the folder `dst_dir`: a rename inside a volume, otherwise a copy
/// whose size is checked before the source is deleted.
pub fn move_(
    src: &dyn Volume,
    sources: &[RelPath],
    dst: &dyn Volume,
    dst_dir: &RelPath,
    conflict: Conflict,
    same_volume: bool,
    task: &Task,
) -> Result<OpReport> {
    let mode = if same_volume { Mode::Rename } else { Mode::Move };
    run(src, sources, dst, Place::new(dst_dir.clone(), conflict, mode), same_volume, task)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Copy,
    /// Copy, then delete the source.
    Move,
    Rename,
}

/// A destination folder and the rules that apply in it.
struct Place {
    dir: RelPath,
    conflict: Conflict,
    mode: Mode,
    /// Created by this operation: only what it wrote itself can be in the way.
    fresh: bool,
    /// Names written by this operation, in lower case. They are never replaced: two
    /// sources with one name, or names that differ only by case on a disk that ignores
    /// it, would otherwise destroy each other.
    written: HashSet<String>,
}

impl Place {
    fn new(dir: RelPath, conflict: Conflict, mode: Mode) -> Self {
        Self { dir, conflict, mode, fresh: false, written: HashSet::new() }
    }
}

struct Frame {
    from: RelPath,
    folder: Entry,
    children: std::vec::IntoIter<Entry>,
    place: Place,
    /// Nothing stayed in the source folder.
    moved: bool,
}

/// Where an item goes.
struct Destination {
    path: RelPath,
    /// Something is there: a folder to merge into, or a file to replace.
    exists: bool,
    /// Rule for the content, if it is a folder.
    conflict: Conflict,
}

enum Step {
    Done { path: RelPath, bytes: u64 },
    Enter(Frame),
    Kept,
}

struct Transfer<'a> {
    src: &'a dyn Volume,
    dst: &'a dyn Volume,
    same_volume: bool,
    task: &'a Task,
    report: OpReport,
    expected_files: u64,
    expected_bytes: u64,
    /// Bytes of the current file already counted as done.
    copied: u64,
    buffer: Vec<u8>,
}

fn run(
    src: &dyn Volume,
    sources: &[RelPath],
    dst: &dyn Volume,
    mut place: Place,
    same_volume: bool,
    task: &Task,
) -> Result<OpReport> {
    check_destination(src, sources, dst, &place.dir, same_volume)?;
    let mut sources = distinct(sources);
    if place.mode != Mode::Copy || place.conflict != Conflict::KeepBoth {
        // An item onto itself: there is nothing to do, and nothing must be touched.
        sources.retain(|s| !is_already_in(src, s, dst, &place.dir, same_volume));
    }
    let mut report = OpReport::default();
    if place.mode != Mode::Copy {
        sources = own(src, sources, &mut report.skipped, task)?;
    }
    let mut t = Transfer {
        src,
        dst,
        same_volume,
        task,
        report,
        expected_files: 0,
        expected_bytes: 0,
        copied: 0,
        buffer: Vec::new(),
    };
    if place.mode == Mode::Rename {
        t.expect(sources.len() as u64, 0);
    } else {
        let m = measure(src, &sources, task)?;
        t.expect(m.files, m.bytes);
        t.buffer = vec![0; BLOCK];
    }
    for from in sources {
        task.check()?;
        match src.stat(&from) {
            Ok(e) => t.tree(from, e, &mut place)?,
            Err(e) => absorb(&mut t.report.skipped, &from, e)?,
        }
    }
    Ok(t.report)
}

/// Refuses what must not even start.
pub(super) fn check_destination(
    src: &dyn Volume,
    sources: &[RelPath],
    dst: &dyn Volume,
    dst_dir: &RelPath,
    same_volume: bool,
) -> Result<()> {
    if !dst_dir.is_root() && dst.stat(dst_dir)?.kind != EntryKind::Dir {
        return Err(Error::new(ErrorCode::Unsupported, "the destination is not a folder").at(dst_dir));
    }
    let real_dir = real_path(dst, dst_dir);
    for s in sources {
        if s.is_root() {
            return Err(Error::new(ErrorCode::Unsupported, "the root of a location cannot be copied or moved"));
        }
        let by_name = same_volume && fold(dst, dst_dir).is_within(&fold(src, s));
        let by_disk = real_dir.as_ref().zip(real_item(src, s)).is_some_and(|(d, s)| d.starts_with(s));
        if by_name || by_disk {
            return Err(Error::new(ErrorCode::IntoItself, "the destination is inside the source").at(s));
        }
    }
    Ok(())
}

/// Whether `item` is directly in the folder `dst_dir`.
fn is_already_in(src: &dyn Volume, item: &RelPath, dst: &dyn Volume, dst_dir: &RelPath, same_volume: bool) -> bool {
    let Some(parent) = item.parent() else { return false };
    (same_volume && fold(src, &parent) == fold(dst, dst_dir))
        || real_path(src, &parent).is_some_and(|p| Some(p) == real_path(dst, dst_dir))
}

/// For comparisons: these volumes ignore the case of names.
fn fold(vol: &dyn Volume, path: &RelPath) -> RelPath {
    let lower = vol.windows_names().then(|| RelPath::parse(&path.as_str().to_lowercase()).ok()).flatten();
    lower.unwrap_or_else(|| path.clone())
}

/// One folder can be reached through two local volumes: `/` also shows `/mnt/disk`.
fn real_path(vol: &dyn Volume, dir: &RelPath) -> Option<PathBuf> {
    vol.local_path(dir)?.canonicalize().ok()
}

/// Same, without following the item itself if it is a link.
fn real_item(vol: &dyn Volume, item: &RelPath) -> Option<PathBuf> {
    Some(real_path(vol, &item.parent()?)?.join(item.file_name()?))
}

impl<'a> Transfer<'a> {
    fn expect(&mut self, files: u64, bytes: u64) {
        self.expected_files += files;
        self.expected_bytes += bytes;
        self.task.set_total(self.expected_bytes, self.expected_files);
    }

    fn tree(&mut self, from: RelPath, entry: Entry, top: &mut Place) -> Result<()> {
        let mut stack = match self.item(from, entry, top)? {
            Step::Enter(f) => vec![f],
            _ => return Ok(()),
        };
        while let Some(frame) = stack.last_mut() {
            if let Some(e) = frame.children.next() {
                self.task.check()?;
                let step = match child(&frame.from, &e) {
                    Ok(path) => self.item(path, e, &mut frame.place)?,
                    Err(s) => {
                        self.report.skipped.push(s);
                        self.count(&e, frame.place.mode);
                        Step::Kept
                    }
                };
                match step {
                    Step::Done { .. } => {}
                    Step::Kept => frame.moved = false,
                    Step::Enter(f) => stack.push(f),
                }
                continue;
            }
            let Some(done) = stack.pop() else { break };
            if !self.leave(done)?
                && let Some(parent) = stack.last_mut()
            {
                parent.moved = false;
            }
        }
        Ok(())
    }

    /// Finishes a folder once its content was handled. `false` if the source stays.
    fn leave(&mut self, f: Frame) -> Result<bool> {
        if f.place.fresh {
            // Last, because writing inside changes the date and may need more rights.
            copy_permissions(self.src, &f.from, self.dst, &f.place.dir);
            self.keep_date(&f.place.dir, f.folder.modified);
        }
        if f.place.mode == Mode::Rename {
            self.task.add_files(1);
        }
        if f.place.mode == Mode::Copy || !f.moved {
            return Ok(false);
        }
        match self.src.remove_dir(&f.from) {
            // The two folders can be one, reached two ways: it is put back.
            Ok(()) if !f.place.fresh && is_gone(self.dst, &f.place.dir) => {
                if let Err(e) = self.dst.create_dir(&f.place.dir) {
                    absorb(&mut self.report.skipped, &f.from, e)?;
                }
                self.keep_date(&f.place.dir, f.folder.modified);
                Ok(false)
            }
            Ok(()) => Ok(true),
            Err(e) => absorb(&mut self.report.skipped, &f.from, e).map(|()| false),
        }
    }

    /// Handles one item; its errors are recorded unless they are fatal.
    fn item(&mut self, from: RelPath, entry: Entry, place: &mut Place) -> Result<Step> {
        self.task.set_current(from.as_str());
        self.copied = 0;
        let mut mode = place.mode;
        let mut step = if mode == Mode::Rename {
            self.rename(&from, &entry, place)
        } else {
            self.copy(&from, &entry, place, mode)
        };
        if mode == Mode::Rename
            && let Err(e) = &step
            && is_other_disk(self.src, e)
        {
            log::debug!("rename refused, copying instead: {e}");
            mode = Mode::Move;
            if entry.kind == EntryKind::Dir {
                let m = measure(self.src, std::slice::from_ref(&from), self.task)?;
                self.expect(m.files, m.bytes);
                self.task.add_files(1);
            } else {
                self.expect(0, entry.size);
            }
            self.buffer.resize(BLOCK, 0);
            step = self.copy(&from, &entry, place, mode);
        }
        let target = match &step {
            Ok(Step::Enter(f)) => Some(&f.place.dir),
            Ok(Step::Done { path, .. }) => Some(path),
            _ => None,
        };
        if let Some(name) = target.and_then(|t| t.file_name()) {
            place.written.insert(name.to_lowercase());
        }
        match step {
            Ok(Step::Enter(f)) => Ok(Step::Enter(f)),
            Ok(Step::Done { path, bytes }) => {
                self.report.files += 1;
                self.report.bytes += bytes;
                self.report.unmeasured |= entry.kind == EntryKind::Dir;
                self.count(&entry, mode);
                Ok(Step::Done { path, bytes })
            }
            Ok(Step::Kept) => Ok(Step::Kept),
            Err(e) => {
                absorb(&mut self.report.skipped, &from, e)?;
                self.count(&entry, mode);
                Ok(Step::Kept)
            }
        }
    }

    /// Progress of an item that is over, copied or not, in line with what was expected.
    fn count(&self, e: &Entry, mode: Mode) {
        if mode == Mode::Rename {
            self.task.add_files(1);
        } else if e.kind != EntryKind::Dir {
            self.task.add_files(1);
            self.task.add_bytes(e.size.saturating_sub(self.copied));
        }
    }

    fn destination(&self, from: &RelPath, entry: &Entry, place: &Place) -> Result<Destination> {
        let name = from.file_name().unwrap_or_default();
        if !self.same_volume {
            check_new_name(name, self.dst.windows_names())?;
        }
        let path = place.dir.join(name)?;
        let ours = place.written.contains(&name.to_lowercase());
        let conflict = if ours && place.conflict == Conflict::Replace { Conflict::Skip } else { place.conflict };
        let free = |path| Ok(Destination { path, exists: false, conflict: place.conflict });
        if place.fresh && !ours {
            return free(path);
        }
        let existing = match self.dst.stat(&path) {
            Ok(e) => e.kind,
            Err(e) if e.code == ErrorCode::NotFound => return free(path),
            Err(e) => return Err(e),
        };
        let is_dir = entry.kind == EntryKind::Dir;
        let mergeable = is_dir && existing == EntryKind::Dir;
        let replaceable = !is_dir && matches!(existing, EntryKind::File | EntryKind::Symlink);
        match conflict {
            Conflict::KeepBoth if self.src.is_alias(name) => Err(real_name_unknown(from)),
            Conflict::KeepBoth => free(self.free_name(&place.dir, name, is_dir)?),
            _ if mergeable => Ok(Destination { path, exists: true, conflict }),
            Conflict::Replace if replaceable => Ok(Destination { path, exists: true, conflict }),
            _ => Err(Error::new(ErrorCode::AlreadyExists, "the name is already taken").at(path)),
        }
    }

    fn free_name(&self, dir: &RelPath, name: &str, is_dir: bool) -> Result<RelPath> {
        let dot = if is_dir { None } else { name.rfind('.').filter(|i| *i > 0) };
        let (stem, extension) = name.split_at(dot.unwrap_or(name.len()));
        for n in 2..100_000 {
            self.task.check()?;
            let candidate = format!("{stem} ({n}){extension}");
            check_new_name(&candidate, false)?;
            let path = dir.join(&candidate)?;
            match self.dst.stat(&path) {
                Ok(_) => {}
                Err(e) if e.code == ErrorCode::NotFound => return Ok(path),
                Err(e) => return Err(e),
            }
        }
        Err(Error::new(ErrorCode::AlreadyExists, "no free name").at(dir))
    }

    fn rename(&mut self, from: &RelPath, entry: &Entry, place: &Place) -> Result<Step> {
        let to = self.destination(from, entry, place)?;
        if to.exists && entry.kind == EntryKind::Dir {
            let children = self.src.list_own(from)?;
            self.expect(children.len() as u64, 0);
            return Ok(enter(from, entry, children, Place::new(to.path, to.conflict, Mode::Rename)));
        }
        if to.exists {
            let old = self.swap(from, &to.path)?;
            self.discard(&old)?;
        } else {
            self.dst.rename(from, &to.path)?;
        }
        Ok(Step::Done { path: to.path, bytes: entry.size })
    }

    fn copy(&mut self, from: &RelPath, entry: &Entry, place: &Place, mode: Mode) -> Result<Step> {
        if from.file_name().is_some_and(|n| self.src.is_alias(n)) {
            return Err(real_name_unknown(from));
        }
        match entry.kind {
            EntryKind::Symlink => return Err(Error::new(ErrorCode::Unsupported, "links are not copied").at(from)),
            EntryKind::Other => return Err(Error::new(ErrorCode::Unsupported, "not a regular file").at(from)),
            EntryKind::File => {
                let to = self.destination(from, entry, place)?;
                self.copy_file(from, entry, &to, mode)?;
                return Ok(Step::Done { path: to.path, bytes: self.copied });
            }
            EntryKind::Dir => {}
        }
        let to = self.destination(from, entry, place)?;
        // Read first: a folder that cannot be read must not appear empty on the other side.
        let children = if mode == Mode::Copy { self.src.list(from)? } else { self.src.list_own(from)? };
        if !to.exists {
            self.dst.create_dir(&to.path)?;
        }
        let mut inside = Place::new(to.path, to.conflict, mode);
        inside.fresh = !to.exists;
        Ok(enter(from, entry, children, inside))
    }

    fn copy_file(&mut self, from: &RelPath, entry: &Entry, to: &Destination, mode: Mode) -> Result<()> {
        // The listing can be old: what counts for a move is the file as it is now.
        let before = if mode == Mode::Move { self.src.stat(from)? } else { entry.clone() };
        let mut input = self.src.open_read(from)?;
        let dir = to.path.parent().unwrap_or_default();
        let mut part = Partial { vol: self.dst, path: temporary(&dir, "part")?, created: false };
        // Declared after `part`: closed before the partial file is removed.
        let mut output = self.dst.create_new(&part.path)?;
        part.created = true;
        copy_permissions(self.src, from, self.dst, &part.path);
        loop {
            self.task.check()?;
            let n = match input.read(&mut self.buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(Error::from(e).at(from)),
            };
            output.write_all(&self.buffer[..n]).map_err(|e| Error::from(e).at(&to.path))?;
            self.copied += n as u64;
            self.task.add_bytes(n as u64);
        }
        output.finish()?;
        drop(input);
        if mode == Mode::Move {
            let written = self.dst.stat(&part.path)?.size;
            if written != self.copied {
                let detail = format!("{written} bytes on the destination instead of {}", self.copied);
                return Err(Error::new(ErrorCode::VerificationFailed, detail).at(&to.path));
            }
            let after = self.src.stat(from)?;
            if (after.size, after.modified) != (before.size, before.modified) || after.size != self.copied {
                return Err(Error::new(ErrorCode::SourceChanged, "changed during the move").at(from));
            }
        }
        self.keep_date(&part.path, before.modified);
        let old = if to.exists {
            Some(self.swap(&part.path, &to.path)?)
        } else {
            self.dst.rename(&part.path, &to.path)?;
            None
        };
        part.created = false;
        let removed = if mode == Mode::Move { self.src.remove_file(from) } else { Ok(()) };
        if let Some(old) = old {
            // The source can be the replaced file itself, reached another way (a share that
            // is also mounted by the system): deleting it then deleted the new copy.
            if mode == Mode::Move && removed.is_ok() && is_gone(self.dst, &to.path) {
                self.dst.rename(&old, &to.path).map_err(|mut e| {
                    e.detail = format!("{}; the file is kept as {old}", e.detail);
                    e
                })?;
            } else {
                self.discard(&old)?;
            }
        }
        removed
    }

    /// Puts `new` in place of `target`, and returns where the old file is now. On error
    /// the old file is back in place.
    fn swap(&self, new: &RelPath, target: &RelPath) -> Result<RelPath> {
        let old = temporary(&target.parent().unwrap_or_default(), "old")?;
        if let Err(mut e) = self.dst.rename(target, &old) {
            // The server may have renamed it before the connection was lost.
            if matches!(e.code, ErrorCode::Unreachable | ErrorCode::AccessDenied)
                && let Err(again) = self.dst.rename(&old, target)
                && again.code != ErrorCode::NotFound
            {
                e.detail = format!("{}; the previous file may be kept as {old} ({})", e.detail, again.detail);
            }
            return Err(e);
        }
        let Err(mut e) = self.dst.rename(new, target) else { return Ok(old) };
        if let Err(again) = self.dst.rename(&old, target) {
            e.detail = format!("{}; the previous file is kept as {old} ({})", e.detail, again.detail);
        }
        Err(e)
    }

    /// Removes a replaced file. The operation itself succeeded, so a failure is only
    /// reported, for the user to know about the file left behind.
    fn discard(&mut self, old: &RelPath) -> Result<()> {
        self.dst.remove_file(old).or_else(|e| absorb(&mut self.report.skipped, old, e))
    }

    fn keep_date(&self, path: &RelPath, modified: Option<i64>) {
        if let Some(ms) = modified
            && let Err(e) = self.dst.set_modified(path, ms)
        {
            log::debug!("date not kept: {e}");
        }
    }
}

/// Whether a rename failed because another disk is mounted somewhere inside the volume.
/// The error code does not tell it: for a local disk the system error number does; a
/// server only gives a general failure, and copying is then the safe way.
fn is_other_disk(vol: &dyn Volume, e: &Error) -> bool {
    const NOT_SAME_DEVICE: i32 = if cfg!(windows) { 17 } else { 18 };
    if vol.local_path(&RelPath::root()).is_some() {
        return e.detail.ends_with(&format!("(os error {NOT_SAME_DEVICE})"));
    }
    matches!(e.code, ErrorCode::Io | ErrorCode::Unsupported)
}

fn is_gone(vol: &dyn Volume, path: &RelPath) -> bool {
    vol.stat(path).is_err_and(|e| e.code == ErrorCode::NotFound)
}

fn real_name_unknown(item: &RelPath) -> Error {
    let detail = "the server shows a short alias, and the real name would be lost: rename it first";
    Error::new(ErrorCode::InvalidName, detail).at(item)
}

fn enter(from: &RelPath, entry: &Entry, children: Vec<Entry>, place: Place) -> Step {
    let children = children.into_iter();
    Step::Enter(Frame { from: from.clone(), folder: entry.clone(), children, place, moved: true })
}

/// A file being written under a temporary name, removed unless it got its final name.
struct Partial<'a> {
    vol: &'a dyn Volume,
    path: RelPath,
    created: bool,
}

impl Drop for Partial<'_> {
    fn drop(&mut self) {
        if self.created
            && let Err(e) = self.vol.remove_file(&self.path)
        {
            log::warn!("partial file left behind: {e}");
        }
    }
}

fn temporary(dir: &RelPath, extension: &str) -> Result<RelPath> {
    // The standard library seeds each `RandomState` at random; no need for a crate.
    let random = RandomState::new().build_hasher().finish();
    dir.join(&format!(".arpent-{random:016x}.{extension}"))
}

/// Keeps scripts executable and private files private between two local disks, within the
/// limits of the umask, which the mode of the file just created shows.
#[cfg(unix)]
fn copy_permissions(src: &dyn Volume, from: &RelPath, dst: &dyn Volume, to: &RelPath) {
    use std::{fs, os::unix::fs::PermissionsExt};
    let (Some(from), Some(to)) = (src.local_path(from), dst.local_path(to)) else { return };
    let mode = |p: &PathBuf| fs::symlink_metadata(p).map(|m| m.permissions().mode());
    let result = mode(&from).and_then(|wanted| {
        let created = mode(&to)?;
        let allowed = created | (created & 0o444) >> 2;
        fs::set_permissions(&to, fs::Permissions::from_mode(wanted & allowed & 0o777))
    });
    if let Err(e) = result {
        log::debug!("permissions not kept: {e}");
    }
}

#[cfg(not(unix))]
fn copy_permissions(_: &dyn Volume, _: &RelPath, _: &dyn Volume, _: &RelPath) {}
