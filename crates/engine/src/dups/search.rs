//! Same size, then same ends, then same content.
use super::{Candidates, FileCopy, Group, HashCache, cache::Hashes, candidates::Class};
use crate::{
    EntryKind, Error, ErrorCode, LocationId, ReadStream, RelPath, Result, Skipped, Task, Volume, ops::is_fatal,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::SeekFrom,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// Read at the start and at the end of each file. Many formats begin alike, and many end alike.
const END: u64 = 64 << 10;
const BLOCK: usize = 1 << 20;
/// For each disk.
const THREADS: usize = 6;
/// From this number of files of one size, they are read by several threads.
const MANY: usize = 64;
/// Whole files read at the same time on one disk: more would make its heads run.
const READS: usize = 2;
/// Examples of files that could not be read.
const MAX_SKIPPED: usize = 500;
const SAVE_EVERY: Duration = Duration::from_secs(120);

/// How to reach a location of the candidates.
pub struct Place {
    pub volume: Arc<dyn Volume>,
    pub disk: String,
}

/// End of a search. The groups were given one by one.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub groups: u64,
    pub files: u64,
    pub excess: u64,
    /// Files left out because one of another location has the same number: one file seen by two
    /// ways, or a disk cloned from another one.
    pub same_file: u64,
    pub skipped: Vec<Skipped>,
}

struct File<'a> {
    copy: FileCopy,
    path: RelPath,
    place: &'a Place,
    hashes: Hashes,
}

/// Paths by location and number.
type Around = HashMap<(LocationId, u64), Vec<String>>;

struct Search<'a> {
    places: &'a HashMap<LocationId, Place>,
    cache: &'a HashCache,
    task: &'a Task,
    on_group: &'a (dyn Fn(Group) + Sync),
    found: Mutex<Found>,
    reading: Mutex<HashMap<&'a str, usize>>,
    released: Condvar,
    saved: Mutex<Instant>,
    /// Folders that are certainly links, or not, among those seen by several ways.
    direct: Mutex<HashMap<(LocationId, String), bool>>,
    /// Locations where a file was missing.
    missing: Mutex<HashSet<LocationId>>,
}

/// Calls `on_group` for each group as soon as it is certain, from any thread. The groups with
/// the most to gain come first, more or less.
///
/// The bytes to read, in the progress, are at first those of all the candidates, and go down
/// when files turn out to be different. After an interruption, what was read is in `cache`: a
/// new search does not read it again.
pub fn search(
    candidates: &Candidates,
    places: &HashMap<LocationId, Place>,
    cache: &HashCache,
    task: &Task,
    on_group: &(dyn Fn(Group) + Sync),
) -> Result<Found> {
    let classes = &candidates.0;
    let files: usize = classes.iter().map(|c| c.files.len()).sum();
    let bytes = classes.iter().map(|c| c.size.saturating_mul(c.files.len() as u64)).fold(0, u64::saturating_add);
    task.set_total(bytes, files as u64);
    let search = Search {
        places,
        cache,
        task,
        on_group,
        found: Mutex::default(),
        reading: Mutex::default(),
        released: Condvar::new(),
        saved: Mutex::new(Instant::now()),
        direct: Mutex::default(),
        missing: Mutex::default(),
    };
    // Each disk has its threads: a slow one must not hold the others.
    let mut by_disk: BTreeMap<Option<&str>, Vec<&Class>> = BTreeMap::new();
    for class in classes {
        let mut disks = class.files.iter().map(|(location, _)| places.get(location).map(|p| p.disk.as_str()));
        let first = disks.next().flatten();
        by_disk.entry(first.filter(|_| disks.all(|d| d == first))).or_default().push(class);
    }
    let by_disk: Vec<(Vec<&Class>, AtomicUsize, Mutex<()>)> =
        by_disk.into_values().map(|classes| (classes, AtomicUsize::new(0), Mutex::default())).collect();
    let stop: Mutex<Option<Error>> = Mutex::default();
    std::thread::scope(|s| {
        for (classes, next, spreading) in &by_disk {
            for _ in 0..THREADS.min(classes.len()) {
                s.spawn(|| {
                    while lock(&stop).is_none()
                        && let Some(class) = classes.get(next.fetch_add(1, Relaxed))
                    {
                        if let Err(e) = search.class(class, spreading) {
                            lock(&stop).get_or_insert(e);
                        }
                    }
                });
            }
        }
    });
    if let Err(e) = cache.save() {
        log::warn!("hashes not saved: {e}");
    }
    // Without the disk, every file seems to be deleted.
    let gone = lock(&search.missing).iter().find_map(|location| {
        let list = places.get(location)?.volume.list(&RelPath::root());
        let reason = match list {
            Ok(entries) if !entries.is_empty() => return None,
            Ok(_) => "nothing there any more".to_owned(),
            Err(e) => e.detail,
        };
        Some(Error::new(ErrorCode::Unreachable, reason).at(location))
    });
    match stop.into_inner().unwrap_or_else(|e| e.into_inner()).or(gone) {
        Some(e) => Err(e),
        None => Ok(search.found.into_inner().unwrap_or_else(|e| e.into_inner())),
    }
}

impl<'a> Search<'a> {
    /// `spreading`: held by the class of this disk that uses more than its own thread.
    fn class(&self, class: &Class, spreading: &Mutex<()>) -> Result<()> {
        let size = class.size;
        let same_ends = self.same_ends(class, spreading)?;
        // Numbers of the files around, asked only if they are of use.
        let mut around = None;
        for files in same_ends.into_values() {
            let count = files.len();
            let distinct = if count > 1 { self.distinct(files, &mut around, class, spreading)? } else { Vec::new() };
            (distinct.len()..count).for_each(|_| self.done(size));
            if distinct.len() == 1 {
                self.done(size);
                continue;
            }
            let mut same: HashMap<[u8; 32], Vec<FileCopy>> = HashMap::new();
            for file in distinct {
                match self.content(&file, size) {
                    Ok(hash) => same.entry(hash).or_default().push(file.copy),
                    Err((e, read)) => self.skip(&file.copy.location, &file.copy.path, e, size - read)?,
                }
            }
            for mut copies in same.into_values().filter(|c| c.len() > 1) {
                copies.sort_by(|a, b| {
                    let key = |c: &FileCopy| (c.path.split('/').count(), c.path.chars().count());
                    key(a).cmp(&key(b)).then_with(|| (&a.path, &a.location).cmp(&(&b.path, &b.location)))
                });
                let group = Group { size, copies };
                {
                    let mut found = lock(&self.found);
                    found.groups += 1;
                    found.files += group.copies.len() as u64;
                    found.excess = found.excess.saturating_add(group.excess());
                }
                (self.on_group)(group);
            }
        }
        Ok(())
    }

    /// The files of a class that are still there, by their ends.
    fn same_ends(&self, class: &Class, spreading: &Mutex<()>) -> Result<HashMap<[u8; 16], Vec<File<'a>>>> {
        let found: Mutex<HashMap<[u8; 16], Vec<File>>> = Mutex::default();
        self.for_each(&class.files, spreading, |location, path| {
            match self.ends(location, path, class.size) {
                Ok(Some(file)) => lock(&found).entry(file.hashes.ends).or_default().push(file),
                Ok(None) => self.done(class.size),
                Err(e) => self.skip(location, path, e, class.size)?,
            }
            self.save_sometimes();
            Ok(())
        })?;
        Ok(found.into_inner().unwrap_or_else(|e| e.into_inner()))
    }

    /// With several threads if there are many files: most of the time is waiting for answers.
    fn for_each(
        &self,
        files: &[(LocationId, String)],
        spreading: &Mutex<()>,
        ask: impl Fn(&LocationId, &str) -> Result<()> + Sync,
    ) -> Result<()> {
        let next = AtomicUsize::new(0);
        let work = || -> Result<()> {
            while let Some((location, path)) = files.get(next.fetch_add(1, Relaxed)) {
                self.task.check()?;
                ask(location, path)?;
            }
            Ok(())
        };
        if files.len() < MANY {
            return work();
        }
        let _alone = lock(spreading);
        std::thread::scope(|s| {
            let helpers: Vec<_> = (1..THREADS).map(|_| s.spawn(work)).collect();
            let panicked = |_| Err(Error::new(ErrorCode::Io, "internal error while reading"));
            helpers.into_iter().fold(work(), |result, h| result.and(h.join().unwrap_or_else(panicked)))
        })
    }

    fn save_sometimes(&self) {
        let Ok(mut saved) = self.saved.try_lock() else { return };
        if saved.elapsed() > SAVE_EVERY {
            if let Err(e) = self.cache.save() {
                log::warn!("hashes not saved: {e}");
            }
            *saved = Instant::now();
        }
    }

    /// Leaves out what is one file seen by several ways.
    ///
    /// Through a link to a folder, both paths can be used: one of them is kept. A link to a file
    /// and a second name of a file free nothing, and nothing tells which path is the real one:
    /// all of them are left out.
    fn distinct(
        &self,
        files: Vec<File<'a>>,
        around: &mut Option<Around>,
        class: &Class,
        spreading: &Mutex<()>,
    ) -> Result<Vec<File<'a>>> {
        if around.is_none() {
            let found: Mutex<Around> = Mutex::default();
            self.for_each(&class.around, spreading, |location, path| {
                let Ok(at) = RelPath::parse(path) else { return Ok(()) };
                if let Some(number) = self.number(location, &at)? {
                    lock(&found).entry((location.clone(), number)).or_default().push(path.to_owned());
                }
                Ok(())
            })?;
            *around = Some(found.into_inner().unwrap_or_else(|e| e.into_inner()));
        }
        let outside = |location: &LocationId, number: u64| {
            around.as_ref().and_then(|a| a.get(&(location.clone(), number))).into_iter().flatten()
        };
        // Whether two names of one file are its name in one folder.
        let is_same_name = |a: (&LocationId, &RelPath), b: (&LocationId, &RelPath)| {
            let folder = |(location, path): (&LocationId, &RelPath)| self.number(location, &path.parent()?).ok()?;
            a.1.file_name() == b.1.file_name() && folder(a).is_some_and(|n| folder(b) == Some(n))
        };
        let mut distinct = Vec::with_capacity(files.len());
        let mut by_number: HashMap<u64, Vec<File>> = HashMap::new();
        for file in files {
            match self.number(&file.copy.location, &file.path)? {
                Some(number) => by_number.entry(number).or_default().push(file),
                None => distinct.push(file),
            }
        }
        for (number, mut same) in by_number {
            same.sort_by(|a, b| (&a.copy.location, &a.path).cmp(&(&b.copy.location, &b.path)));
            let first = (&same[0].copy.location, &same[0].path);
            let elsewhere = same.iter().filter(|f| f.copy.location != *first.0).count();
            lock(&self.found).same_file += elsewhere as u64;
            let is_one_folder = same.iter().all(|f| {
                let location = &f.copy.location;
                is_same_name(first, (location, &f.path))
                    && outside(location, number)
                        .all(|p| RelPath::parse(p).is_ok_and(|p| is_same_name(first, (location, &p))))
            });
            // A single name has nothing to be compared with, not even its folder.
            if !is_one_folder && (same.len() > 1 || outside(first.0, number).next().is_some()) {
                continue;
            }
            // A path that goes through a link is refused later: another one is better.
            let direct = if same.len() == 1 { None } else { same.iter().position(|f| self.is_direct(f)) };
            distinct.push(same.swap_remove(direct.unwrap_or(0)));
        }
        Ok(distinct)
    }

    fn number(&self, location: &LocationId, path: &RelPath) -> Result<Option<u64>> {
        self.task.check()?;
        let Some(place) = self.places.get(location) else { return Ok(None) };
        place.volume.identity(path).or_else(|e| if is_fatal(e.code) { Err(e) } else { Ok(None) })
    }

    fn is_direct(&self, file: &File) -> bool {
        let dir = file.path.parent().unwrap_or_default();
        let key = (file.copy.location.clone(), dir.to_string());
        if let Some(known) = lock(&self.direct).get(&key) {
            return *known;
        }
        let direct = file.place.volume.check_own_ancestors(&dir).is_ok() && file.place.volume.list_own(&dir).is_ok();
        lock(&self.direct).insert(key, direct);
        direct
    }

    /// A file that will not be read, or no further.
    fn done(&self, size: u64) {
        self.task.lower_total(size);
        self.task.add_files(1);
    }

    fn skip(&self, location: &LocationId, path: &str, reason: Error, size: u64) -> Result<()> {
        if is_fatal(reason.code) {
            return Err(reason);
        }
        self.done(size);
        if reason.code == ErrorCode::NotFound {
            lock(&self.missing).insert(location.clone());
        }
        let mut found = lock(&self.found);
        // Deleted or changed since the scan: nothing to tell.
        if !matches!(reason.code, ErrorCode::NotFound | ErrorCode::FileChanged) && found.skipped.len() < MAX_SKIPPED {
            found.skipped.push(Skipped { path: path.to_owned(), reason });
        }
        Ok(())
    }

    /// `None` if the file is not any more what the scan saw.
    fn ends(&self, location: &LocationId, path: &str, size: u64) -> Result<Option<File<'a>>> {
        let Some(place) = self.places.get(location) else {
            return Err(Error::new(ErrorCode::NotFound, "unknown location").at(location));
        };
        let at = RelPath::parse(path)?;
        let entry = place.volume.stat(&at)?;
        // Without anything on the disk, it is only in the cloud: reading it would download it.
        if entry.kind != EntryKind::File || entry.size != size || entry.on_disk == 0 {
            return Ok(None);
        }
        let hashes = match self.cache.get(location, path, size, entry.modified) {
            Some(known) => known,
            None => {
                self.task.set_current(path);
                let hashes = read_ends(&mut *place.volume.open_read(&at)?, size).map_err(|e| e.at(path))?;
                self.cache.put(location, path, size, entry.modified, hashes);
                hashes
            }
        };
        let copy = FileCopy { location: location.clone(), path: path.to_owned(), modified: entry.modified };
        Ok(Some(File { copy, path: at, place, hashes }))
    }

    /// An error comes with the number of bytes that were read before it.
    fn content(&self, file: &File<'a>, size: u64) -> Result<[u8; 32], (Error, u64)> {
        let mut read = 0;
        self.read_content(file, size, &mut read).map_err(|e| (e, read))
    }

    fn read_content(&self, file: &File<'a>, size: u64, done: &mut u64) -> Result<[u8; 32]> {
        if let Some(hash) = file.hashes.content {
            self.done(size);
            return Ok(hash);
        }
        let _turn = self.turn(&file.place.disk)?;
        self.task.set_current(&*file.copy.path);
        let mut input = file.place.volume.open_read(&file.path)?;
        let mut hasher = blake3::Hasher::new();
        let mut block = vec![0; BLOCK];
        loop {
            self.task.check()?;
            let n = input.read(&mut block).map_err(|e| Error::from(e).at(&file.copy.path))?;
            if n == 0 {
                break;
            }
            if *done + n as u64 > size {
                return Err(Error::new(ErrorCode::FileChanged, "longer than expected").at(&file.copy.path));
            }
            *done += n as u64;
            hasher.update(&block[..n]);
            self.task.add_bytes(n as u64);
        }
        if *done != size {
            return Err(Error::new(ErrorCode::FileChanged, "the size changed while reading").at(&file.copy.path));
        }
        let hash = *hasher.finalize().as_bytes();
        let FileCopy { location, path, modified } = &file.copy;
        self.cache.put(location, path, size, *modified, Hashes { content: Some(hash), ..file.hashes });
        self.task.add_files(1);
        self.save_sometimes();
        Ok(hash)
    }

    /// Waits until few enough files are being read on this disk.
    fn turn(&self, disk: &'a str) -> Result<Turn<'_, 'a>> {
        let mut reading = lock(&self.reading);
        loop {
            self.task.check()?;
            let count = reading.entry(disk).or_default();
            if *count < READS {
                *count += 1;
                return Ok(Turn { search: self, disk });
            }
            let wait = Duration::from_millis(200);
            reading = self.released.wait_timeout(reading, wait).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

struct Turn<'s, 'a> {
    search: &'s Search<'a>,
    disk: &'a str,
}

impl Drop for Turn<'_, '_> {
    fn drop(&mut self) {
        if let Some(count) = lock(&self.search.reading).get_mut(self.disk) {
            *count -= 1;
        }
        self.search.released.notify_all();
    }
}

/// A small file is read whole: its content is then known too.
fn read_ends(input: &mut dyn ReadStream, size: u64) -> Result<Hashes> {
    let short = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::UnexpectedEof => Error::new(ErrorCode::FileChanged, "shorter than expected"),
        _ => e.into(),
    };
    let whole = size <= 2 * END;
    let mut data = vec![0; if whole { size } else { 2 * END } as usize];
    if whole {
        input.read_exact(&mut data).map_err(short)?;
    } else {
        let (start, end) = data.split_at_mut(END as usize);
        input.read_exact(start).map_err(short)?;
        input.seek(SeekFrom::Start(size - END))?;
        input.read_exact(end).map_err(short)?;
    }
    let hash = *blake3::hash(&data).as_bytes();
    let (ends, _) = hash.split_first_chunk::<16>().expect("32 bytes");
    Ok(Hashes { ends: *ends, content: whole.then_some(hash) })
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
