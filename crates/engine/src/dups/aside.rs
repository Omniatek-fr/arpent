//! Moving copies out of the way, inside their disk; putting them back; deleting them.
use super::{
    ASIDE_FOLDER, Batch, FileCopy,
    journal::{Item, Journal, file_of},
};
use crate::{
    Entry, EntryKind, Error, ErrorCode, LocationId, ReadStream, RelPath, Result, Skipped, Task, Volume,
    fs::is_unconfirmed,
    ops::{OpReport, is_fatal},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, TryLockError},
};

const BLOCK: usize = 1 << 20;

/// One copy to set aside, and the one that stays.
#[derive(Debug, Clone)]
pub struct Move {
    pub size: u64,
    pub remove: FileCopy,
    pub keep: FileCopy,
}

/// Gives the volume of a location, connecting if needed.
pub type Open<'a> = &'a (dyn Fn(&str) -> Result<Arc<dyn Volume>> + Sync);

/// What was done, even if an error stopped it.
#[derive(Debug, Default)]
pub struct Outcome {
    pub report: OpReport,
    /// Where files left their place or came back, or where the folder of what is aside is.
    pub changed: Vec<(LocationId, RelPath)>,
    /// The copies that were set aside.
    pub moved: Vec<FileCopy>,
    pub error: Option<Error>,
}

/// The journals of what was set aside, in a folder of the application.
pub struct SetAside {
    home: PathBuf,
    /// Held during an operation.
    working: Mutex<()>,
    journals: Mutex<BTreeMap<String, Journal>>,
}

/// What an operation learns about folders, not to ask again for each file.
#[derive(Default)]
struct Folders {
    /// Why nothing can be moved or deleted in a folder, if so.
    own: HashMap<(LocationId, RelPath), Option<Error>>,
    present: HashSet<(LocationId, RelPath)>,
}

impl Folders {
    fn check_own(&mut self, location: &str, volume: &dyn Volume, dir: &RelPath) -> Result<()> {
        let refusal = self
            .own
            .entry((location.to_owned(), dir.clone()))
            .or_insert_with(|| volume.check_own_ancestors(dir).and_then(|()| volume.list_own(dir)).err());
        refusal.clone().map_or(Ok(()), Err)
    }

    /// Creates a folder and those above it, if they are missing.
    fn create(&mut self, location: &str, volume: &dyn Volume, dir: &RelPath) -> Result<()> {
        if dir.is_root() || self.present.contains(&(location.to_owned(), dir.clone())) {
            return Ok(());
        }
        match volume.stat(dir) {
            Ok(e) if e.kind == EntryKind::Dir => {}
            Ok(_) => return Err(Error::new(ErrorCode::AlreadyExists, "a file has the name of the folder").at(dir)),
            Err(e) if e.code == ErrorCode::NotFound => {
                self.create(location, volume, &dir.parent().unwrap_or_default())?;
                match volume.create_dir(dir) {
                    Err(e) if e.code != ErrorCode::AlreadyExists => return Err(e),
                    _ => {}
                }
            }
            Err(e) => return Err(e),
        }
        self.present.insert((location.to_owned(), dir.clone()));
        Ok(())
    }
}

/// Moves whose files are in the same location.
struct Pending<'a> {
    of: &'a Move,
    from: RelPath,
    /// Number of names in the shortest folder that can hold what is set aside.
    depth: usize,
}

enum Moved {
    Yes,
    /// The folder of what is aside is on another file system: a deeper one may do.
    Elsewhere(Error),
}

impl SetAside {
    pub fn open(home: PathBuf) -> Self {
        let mut journals = BTreeMap::new();
        for file in std::fs::read_dir(&home).into_iter().flatten().flatten() {
            let file = file.path();
            if file.extension().is_none_or(|e| e != "jsonl") {
                continue;
            }
            match Journal::load(&file) {
                Ok(journal) if journal.is_empty() => {
                    let _ = journal.delete();
                }
                Ok(journal) => {
                    journals.insert(journal.id.clone(), journal);
                }
                Err(e) => log::error!("{e}"),
            }
        }
        Self { home, working: Mutex::default(), journals: Mutex::new(journals) }
    }

    fn journals(&self) -> MutexGuard<'_, BTreeMap<String, Journal>> {
        self.journals.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn journal<T>(&self, id: &str, work: impl FnOnce(&mut Journal) -> Result<T>) -> Result<T> {
        let mut journals = self.journals();
        work(journals.get_mut(id).ok_or_else(|| Error::new(ErrorCode::NotFound, "unknown batch").at(id))?)
    }

    fn alone(&self) -> Result<MutexGuard<'_, ()>> {
        match self.working.try_lock() {
            Ok(guard) => Ok(guard),
            Err(TryLockError::Poisoned(e)) => Ok(e.into_inner()),
            Err(TryLockError::WouldBlock) => Err(Error::new(ErrorCode::Busy, "files are being set aside or put back")),
        }
    }

    /// The most recent first.
    pub fn batches(&self) -> Vec<Batch> {
        let mut batches: Vec<Batch> = self.journals().values().filter(|j| !j.is_empty()).map(Journal::batch).collect();
        batches.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.id.cmp(&a.id)));
        batches
    }

    /// Files of a batch that are still aside: where they were, and their size.
    pub fn files(&self, id: &str, from: usize, count: usize) -> Result<Vec<(String, u64)>> {
        self.journal(id, |j| Ok(j.aside().skip(from).take(count).map(|(_, i)| (i.from.to_string(), i.size)).collect()))
    }

    /// Takes a batch out of the list. Its files, if they still exist, stay where they are.
    pub fn forget(&self, id: &str) -> Result<()> {
        let _alone = self.alone()?;
        match self.journals().remove(id) {
            Some(journal) => journal.delete(),
            None => Ok(()),
        }
    }

    /// Moves the copies into [`ASIDE_FOLDER`], on their own disk. A file that changed since the
    /// search, or whose kept copy did, stays and is reported.
    ///
    /// `at`: now, in milliseconds since 1970-01-01 UTC. `stamp`: the same for people, which
    /// names the folder.
    pub fn set_aside(&self, open: Open, moves: &[Move], at: i64, stamp: &str, task: &Task) -> Outcome {
        let mut out = Outcome::default();
        if let Err(e) = self.alone().and_then(|_alone| self.move_all(open, moves, at, stamp, task, &mut out)) {
            out.error = Some(e);
        }
        out
    }

    fn move_all(&self, open: Open, moves: &[Move], at: i64, stamp: &str, task: &Task, out: &mut Outcome) -> Result<()> {
        task.set_total(moves.iter().map(|m| m.size).sum(), moves.len() as u64);
        let removed: HashSet<(&str, &str)> =
            moves.iter().map(|m| (m.remove.location.as_str(), m.remove.path.as_str())).collect();
        let mut by_location: BTreeMap<&str, Vec<Pending>> = BTreeMap::new();
        for m in moves {
            let from = RelPath::parse(&m.remove.path)?;
            // The last copy would go.
            if removed.contains(&(m.keep.location.as_str(), m.keep.path.as_str()))
                || is_aside(&m.keep.path)
                || is_aside(&m.remove.path)
            {
                let reason = Error::new(ErrorCode::Unsupported, "one of both copies is, or is to be, set aside");
                skip(out, &from, reason.at(&m.keep.path))?;
                continue;
            }
            by_location.entry(&m.remove.location).or_default().push(Pending { of: m, from, depth: 0 });
        }
        // Copies that files already aside rely on.
        let kept: HashSet<(LocationId, String)> = self
            .journals()
            .values()
            .flat_map(|j| j.aside().map(|(_, i)| (i.keep.location.clone(), i.keep.path.clone())))
            .collect();
        let mut folders = Folders::default();
        for (location, mut pending) in by_location {
            let volume = open(location)?;
            // By depth and folder tried: the batch, or why there is none.
            let mut bases: HashMap<RelPath, Result<String>> = HashMap::new();
            while !pending.is_empty() {
                task.check()?;
                let mut batches: BTreeMap<String, Vec<Pending>> = BTreeMap::new();
                for p in std::mem::take(&mut pending) {
                    match self.base(&*volume, location, &p, at, stamp, &mut bases) {
                        Ok(id) => batches.entry(id).or_default().push(p),
                        Err(e) => skip(out, &p.from, e)?,
                    }
                }
                for (id, files) in batches {
                    let result = self.move_batch(open, location, &*volume, &id, files, &kept, &mut folders, task, out);
                    self.finish(&*volume, &id, out)?;
                    if !self.journals().contains_key(&id) {
                        bases.retain(|_, base| base.as_ref().ok() != Some(&id));
                    }
                    pending.extend(result?);
                }
            }
        }
        Ok(())
    }

    /// The batch for a file: in the highest folder above it where one can be created. A whole
    /// disk rarely lets its users write at its root, a home folder does.
    fn base(
        &self,
        volume: &dyn Volume,
        location: &str,
        file: &Pending,
        at: i64,
        stamp: &str,
        known: &mut HashMap<RelPath, Result<String>>,
    ) -> Result<String> {
        let mut above: Vec<RelPath> = std::iter::successors(file.from.parent(), RelPath::parent).collect();
        above.reverse();
        let mut refusal = None;
        for top in above.into_iter().skip(file.depth) {
            let batch = known.entry(top.clone()).or_insert_with(|| self.new_batch(volume, location, &top, at, stamp));
            match batch {
                Ok(id) => return Ok(id.clone()),
                Err(e) if matches!(e.code, ErrorCode::Unreachable | ErrorCode::NoSpace) => return Err(e.clone()),
                Err(e) => refusal = Some(e.clone()),
            }
        }
        // `ReadOnly` would stop everything, but another folder can be on another disk.
        Err(refusal.map_or_else(
            || Error::new(ErrorCode::Unsupported, "no folder on the same disk to set it aside"),
            |e| if e.code == ErrorCode::ReadOnly { Error { code: ErrorCode::AccessDenied, ..e } } else { e },
        ))
    }

    fn new_batch(&self, volume: &dyn Volume, location: &str, top: &RelPath, at: i64, stamp: &str) -> Result<String> {
        let aside = top.join(ASIDE_FOLDER)?;
        match volume.create_dir(&aside) {
            Err(e) if e.code == ErrorCode::AlreadyExists => {
                // Not a link that someone left there.
                volume.check_own_ancestors(&aside)?;
                volume.list_own(&aside)?;
            }
            created => created?,
        }
        // Another computer can set files aside on the same share, at the same second.
        for n in 1..1000 {
            let id = if n == 1 { stamp.to_owned() } else { format!("{stamp}-{n}") };
            if self.journals().contains_key(&id) || file_of(&self.home, &id).exists() {
                continue;
            }
            let folder = aside.join(&id)?;
            match volume.create_dir(&folder) {
                Err(e) if e.code == ErrorCode::AlreadyExists => continue,
                created => created?,
            }
            std::fs::create_dir_all(&self.home)?;
            self.journals().insert(id.clone(), Journal::new(&self.home, &id, location, folder, at));
            return Ok(id);
        }
        Err(Error::new(ErrorCode::AlreadyExists, "no free name").at(aside))
    }

    /// Gives back the files that need a folder on another file system.
    #[allow(clippy::too_many_arguments)]
    fn move_batch<'a>(
        &self,
        open: Open,
        location: &str,
        volume: &dyn Volume,
        id: &str,
        files: Vec<Pending<'a>>,
        kept: &HashSet<(LocationId, String)>,
        folders: &mut Folders,
        task: &Task,
        out: &mut Outcome,
    ) -> Result<Vec<Pending<'a>>> {
        let folder = self.journal(id, |j| Ok(j.folder.clone()))?;
        let top = folder.parent().and_then(|f| f.parent()).unwrap_or_default();
        let depth = top.components().count();
        let mut items = Vec::with_capacity(files.len());
        for p in &files {
            let below = p.from.components().skip(depth);
            let to = { below }.try_fold(folder.clone(), |path, name| path.join(name))?;
            let m = p.of;
            items.push(Item {
                size: m.size,
                modified: m.remove.modified,
                from: p.from.clone(),
                to,
                keep: m.keep.clone(),
            });
        }
        out.changed.push((location.to_owned(), folder.parent().unwrap_or_default()));
        let first = self.journal(id, |j| j.add(items.clone()))?;

        let mut elsewhere = Vec::new();
        let mut files = files.into_iter().zip(items).enumerate();
        let result = loop {
            let Some((n, (p, item))) = files.next() else { break Ok(()) };
            let number = first + n;
            task.set_current(p.from.as_str());
            let keep = task.check().and_then(|()| open(&item.keep.location).map_err(|e| e.at(&item.keep.path)));
            let result = match keep {
                Ok(keep) => self.move_one(location, volume, &*keep, id, number, &item, folders),
                Err(e) => self.journal(id, |j| j.gone([number])).and(Err(e)),
            };
            match result {
                Ok(Moved::Yes) => {
                    out.report.files += 1;
                    out.report.bytes += item.size;
                    out.moved.push(p.of.remove.clone());
                    out.changed.push((location.to_owned(), item.from.parent().unwrap_or_default()));
                    // They now rely on the one that stays.
                    if kept.contains(&(location.to_owned(), item.from.to_string())) {
                        for journal in self.journals().values_mut() {
                            journal.keep_instead((location, &item.from), &item.keep)?;
                        }
                    }
                }
                Ok(Moved::Elsewhere(e)) if p.from.components().count() > depth + 1 => {
                    log::debug!("set aside deeper: {e}");
                    self.journal(id, |j| j.gone([number]))?;
                    elsewhere.push(Pending { depth: depth + 1, ..p });
                    continue;
                }
                Ok(Moved::Elsewhere(e)) => {
                    self.journal(id, |j| j.gone([number]))?;
                    skip(out, &item.from, e)?;
                }
                Err(e) => {
                    // Without the disk, every file would seem to be missing.
                    let stop = check_present(volume, &folder).and_then(|()| skip(out, &item.from, e));
                    if stop.is_err() {
                        break stop;
                    }
                }
            }
            task.add_files(1);
            task.add_bytes(item.size);
        };
        // Announced, and not even tried.
        self.journal(id, |j| j.gone(files.map(|(n, _)| first + n)))?;
        result.map(|()| elsewhere)
    }

    /// When this fails, the file is where it was and the journal says so, except if nothing
    /// is known any more because the storage does not answer.
    #[allow(clippy::too_many_arguments)]
    fn move_one(
        &self,
        location: &str,
        volume: &dyn Volume,
        keep_volume: &dyn Volume,
        id: &str,
        number: usize,
        item: &Item,
        folders: &mut Folders,
    ) -> Result<Moved> {
        let not_moved = |e: Error| match self.journal(id, |j| j.gone([number])) {
            Ok(()) => e,
            Err(e) => e,
        };
        let keep = RelPath::parse(&item.keep.path).map_err(not_moved)?;
        let ready = (|| -> Result<Entry> {
            let parent = item.from.parent().unwrap_or_default();
            folders.check_own(location, volume, &parent)?;
            check_unchanged(volume, &item.from, item.size, item.modified)?;
            let kept = check_unchanged(keep_volume, &keep, item.size, item.keep.modified).map_err(no_other_copy)?;
            let same_path = item.keep.location == location && keep == item.from;
            if same_path || is_same_file(volume, &item.from, keep_volume, &keep)? {
                return Err(same_file(&item.from));
            }
            folders.create(location, volume, &item.to.parent().unwrap_or_default())?;
            Ok(kept)
        })();
        let kept = ready.map_err(not_moved)?;

        if let Err(e) = volume.rename(&item.from, &item.to) {
            // The answer can be lost after the work was done, or before it is.
            if volume.stat(&item.to).is_err() || volume.stat(&item.from).is_ok() {
                if is_unconfirmed(&e) || volume.stat(&item.from).is_err() {
                    return Err(e);
                }
                if matches!(e.code, ErrorCode::Io | ErrorCode::Unsupported) {
                    return Ok(Moved::Elsewhere(e));
                }
                return Err(not_moved(e));
            }
        }
        // Some servers follow a link to a file, but move the link itself: it can lead nowhere now.
        if let Err(e) = check_unchanged(volume, &item.to, item.size, item.modified) {
            volume.rename(&item.to, &item.from).map_err(|_| e.clone())?;
            return Err(not_moved(e));
        }

        // If the copy to keep went away with this one, they were one file.
        let seen = keep_volume.look_again(&keep.parent().unwrap_or_default());
        let still_there = seen.and_then(|()| keep_volume.stat(&keep)).and_then(|now| {
            if (now.kind, now.size, now.modified) != (kept.kind, kept.size, kept.modified) {
                return Err(changed(&keep));
            }
            keep_volume.open_read(&keep).map(drop)
        });
        if let Err(e) = still_there {
            volume.rename(&item.to, &item.from)?;
            let gone = e.code == ErrorCode::NotFound;
            return Err(not_moved(if gone { same_file(&item.from) } else { e.at(&keep) }));
        }
        Ok(Moved::Yes)
    }

    /// Puts the files of a batch back where they were. Never replaces.
    pub fn restore(&self, open: Open, id: &str, task: &Task) -> Outcome {
        self.each(open, id, task, |volume, location, item, folders| {
            folders.create(location, volume, &item.from.parent().unwrap_or_default())?;
            volume.rename(&item.to, &item.from)?;
            task.add_bytes(item.size);
            Ok(())
        })
    }

    /// Deletes for good the files of a batch, each one after reading it and its kept copy and
    /// finding them equal.
    pub fn empty(&self, open: Open, id: &str, task: &Task) -> Outcome {
        self.each(open, id, task, |volume, location, item, folders| {
            folders.check_own(location, volume, &item.to.parent().unwrap_or_default())?;
            let absent = |e: Error| no_other_copy(e.at(&item.keep.path));
            let keep_volume = open(&item.keep.location).map_err(absent)?;
            let keep = RelPath::parse(&item.keep.path)?;
            let aside = volume.stat(&item.to)?;
            keep_volume.look_again(&keep.parent().unwrap_or_default()).map_err(absent)?;
            let kept = keep_volume.stat(&keep).map_err(absent)?;
            if aside.kind != EntryKind::File || kept.kind != EntryKind::File || kept.size != aside.size {
                return Err(different(&item.keep));
            }
            if is_aside(&item.keep.path) || is_same_file(volume, &item.to, &*keep_volume, &keep)? {
                return Err(same_file(&item.to));
            }
            let mut one = volume.open_read(&item.to)?;
            let mut other = keep_volume.open_read(&keep).map_err(absent)?;
            if !same_content(&mut *one, &mut *other, aside.size, task)? {
                return Err(different(&item.keep));
            }
            drop((one, other));
            // Someone may have written in one of them meanwhile.
            check_unchanged(&*keep_volume, &keep, kept.size, kept.modified).map_err(absent)?;
            check_unchanged(volume, &item.to, aside.size, aside.modified)?;
            volume.remove_file(&item.to)
        })
    }

    /// Does `work` on each file of a batch that is still aside.
    fn each(
        &self,
        open: Open,
        id: &str,
        task: &Task,
        mut work: impl FnMut(&dyn Volume, &str, &Item, &mut Folders) -> Result<()>,
    ) -> Outcome {
        let mut out = Outcome::default();
        let result = (|| {
            let _alone = self.alone()?;
            let (location, folder, items) = self.journal(id, |j| {
                let items: Vec<(usize, Item)> = j.aside().map(|(n, i)| (n, i.clone())).collect();
                Ok((j.location.clone(), j.folder.clone(), items))
            })?;
            task.set_total(items.iter().map(|(_, i)| i.size).sum(), items.len() as u64);
            let volume = open(&location)?;
            // Another disk can be at the place of the one that holds the files: then none of
            // them is found, and they must not be forgotten.
            check_present(&*volume, &folder)?;
            volume.check_own_ancestors(&folder)?;
            volume.list_own(&folder)?;
            out.changed.push((location.clone(), folder.parent().unwrap_or_default()));
            let mut folders = Folders::default();
            let result = items.iter().try_for_each(|(number, item)| {
                task.check()?;
                task.set_current(item.from.as_str());
                let done = work(&*volume, &location, item, &mut folders);
                // After an error too: the answer can be lost after the work was done, and the
                // file may have been taken away by other means.
                let gone = match &done {
                    Ok(()) => true,
                    Err(e) if e.code == ErrorCode::Cancelled => false,
                    Err(e) if is_unconfirmed(e) => false,
                    Err(_) => {
                        let gone = volume.stat(&item.to).is_err_and(|e| e.code == ErrorCode::NotFound);
                        // Without the disk, every file would seem to be missing.
                        if gone {
                            check_present(&*volume, &folder)?;
                        }
                        gone
                    }
                };
                if gone {
                    self.journal(id, |j| j.gone([*number]))?;
                    out.changed.push((location.clone(), item.from.parent().unwrap_or_default()));
                }
                match done {
                    Ok(()) => {
                        out.report.files += 1;
                        out.report.bytes += item.size;
                    }
                    // Back in its place, probably after a power cut.
                    Err(_) if gone && volume.stat(&item.from).is_ok() => {}
                    Err(e) => skip(&mut out, &item.from, e)?,
                }
                task.add_files(1);
                Ok(())
            });
            self.finish(&*volume, id, &mut out)?;
            result
        })();
        out.error = result.err();
        out.changed.sort();
        out.changed.dedup();
        out
    }

    /// Removes the folders that are empty, and the journal if nothing is aside any more.
    fn finish(&self, volume: &dyn Volume, id: &str, out: &mut Outcome) -> Result<()> {
        out.changed.sort();
        out.changed.dedup();
        let Some(folders) = self.journals().get(id).filter(|j| j.is_empty()).map(|j| j.folders.clone()) else {
            return Ok(());
        };
        // `remove_dir` refuses a folder that holds something. The deepest first.
        for folder in folders.iter().rev() {
            let _ = volume.remove_dir(folder);
        }
        if let Some(aside) = folders.first().and_then(RelPath::parent) {
            let _ = volume.remove_dir(&aside);
        }
        let journal = self.journals().remove(id);
        journal.map_or(Ok(()), Journal::delete)
    }
}

fn is_aside(path: &str) -> bool {
    path.split('/').any(|name| name.eq_ignore_ascii_case(ASIDE_FOLDER))
}

/// Records why a file was left, unless nothing more can be done.
fn skip(out: &mut Outcome, path: &RelPath, reason: Error) -> Result<()> {
    if is_fatal(reason.code) {
        return Err(reason);
    }
    out.report.skipped.push(Skipped { path: path.to_string(), reason });
    Ok(())
}

fn changed(path: &RelPath) -> Error {
    Error::new(ErrorCode::FileChanged, "changed since the search").at(path)
}
fn same_file(path: &RelPath) -> Error {
    Error::new(ErrorCode::SameFile, "both paths lead to one file").at(path)
}
/// For an error about the copy to keep.
fn no_other_copy(e: Error) -> Error {
    let gone = matches!(e.code, ErrorCode::NotFound | ErrorCode::FileChanged);
    if gone { Error { code: ErrorCode::NoOtherCopy, ..e } } else { e }
}
fn different(keep: &FileCopy) -> Error {
    Error::new(ErrorCode::NoOtherCopy, "the copy that was kept is different now").at(&keep.path)
}

fn check_unchanged(volume: &dyn Volume, path: &RelPath, size: u64, modified: Option<i64>) -> Result<Entry> {
    let entry = volume.stat(path)?;
    if entry.kind != EntryKind::File || entry.size != size || entry.modified != modified {
        return Err(changed(path));
    }
    Ok(entry)
}

/// `NotFound` for the folder of a batch: its disk was unplugged, or someone deleted it.
fn check_present(volume: &dyn Volume, folder: &RelPath) -> Result<()> {
    volume.stat(folder).map(drop)
}

/// In doubt, they are: two copies on two disks can have the same number if one disk was cloned
/// from the other. Nothing distinguishes them from one file seen by two ways.
fn is_same_file(a: &dyn Volume, path_a: &RelPath, b: &dyn Volume, path_b: &RelPath) -> Result<bool> {
    let (a, b) = (a.identity(path_a)?, b.identity(path_b)?);
    Ok(a.is_some() && a == b)
}

fn same_content(a: &mut dyn ReadStream, b: &mut dyn ReadStream, size: u64, task: &Task) -> Result<bool> {
    let (mut x, mut y) = (vec![0; BLOCK], vec![0; BLOCK]);
    let mut done = 0;
    loop {
        task.check()?;
        let n = fill(a, &mut x)?;
        if fill(b, &mut y)? != n || x[..n] != y[..n] {
            return Ok(false);
        }
        done += n as u64;
        task.add_bytes(n as u64);
        if n < BLOCK {
            return Ok(done == size);
        }
    }
}

/// Less than the length of `block` only at the end of the file.
fn fill(input: &mut dyn ReadStream, block: &mut [u8]) -> Result<usize> {
    let mut len = 0;
    while len < block.len() {
        match input.read(&mut block[len..]) {
            Ok(0) => break,
            Ok(n) => len += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(len)
}
