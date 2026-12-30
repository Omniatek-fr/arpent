//! Same size, then same ends, then same content.
use super::{Candidates, FileCopy, Group, HashCache, cache::Hashes, candidates::Class};
use crate::{
    EntryKind, Error, ErrorCode, LocationId, ReadStream, RelPath, Result, Skipped, Task, Volume, ops::is_fatal,
};
use std::{
    collections::{HashMap, HashSet},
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
const THREADS: usize = 6;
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
    pub skipped: Vec<Skipped>,
}

struct File<'a> {
    copy: FileCopy,
    path: RelPath,
    place: &'a Place,
    hashes: Hashes,
}

struct Search<'a> {
    places: &'a HashMap<LocationId, Place>,
    cache: &'a HashCache,
    task: &'a Task,
    on_group: &'a (dyn Fn(Group) + Sync),
    found: Mutex<Found>,
    reading: Mutex<HashMap<&'a str, usize>>,
    released: Condvar,
    saved: Mutex<Instant>,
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
    };
    let next = AtomicUsize::new(0);
    let stop: Mutex<Option<Error>> = Mutex::default();
    std::thread::scope(|s| {
        for _ in 0..THREADS.min(classes.len()) {
            s.spawn(|| {
                while lock(&stop).is_none()
                    && let Some(class) = classes.get(next.fetch_add(1, Relaxed))
                {
                    if let Err(e) = search.class(class) {
                        lock(&stop).get_or_insert(e);
                    }
                }
            });
        }
    });
    if let Err(e) = cache.save() {
        log::warn!("hashes not saved: {e}");
    }
    match stop.into_inner().unwrap_or_else(|e| e.into_inner()) {
        Some(e) => Err(e),
        None => Ok(search.found.into_inner().unwrap_or_else(|e| e.into_inner())),
    }
}

impl<'a> Search<'a> {
    fn class(&self, class: &Class) -> Result<()> {
        let size = class.size;
        let mut same_ends: HashMap<[u8; 16], Vec<File>> = HashMap::new();
        for (location, path) in &class.files {
            self.task.check()?;
            match self.ends(location, path, size) {
                Ok(Some(file)) => same_ends.entry(file.hashes.ends).or_default().push(file),
                Ok(None) => self.done(size),
                Err(e) => self.skip(path, e, size)?,
            }
        }
        for files in same_ends.into_values() {
            let mut numbers = HashSet::new();
            let mut distinct = Vec::with_capacity(files.len());
            let alone = files.len() == 1;
            for file in files {
                // One file seen by two ways. The numbers of two disks have nothing in common,
                // but an equal number and an equal content are not a coincidence.
                let number = if alone { None } else { file.place.volume.identity(&file.path).unwrap_or(None) };
                if alone || number.is_some_and(|n| !numbers.insert(n)) {
                    self.done(size);
                } else {
                    distinct.push(file);
                }
            }
            if distinct.len() == 1 {
                self.done(size);
                continue;
            }
            let mut same: HashMap<[u8; 32], Vec<FileCopy>> = HashMap::new();
            for file in distinct {
                match self.content(&file, size) {
                    Ok(hash) => same.entry(hash).or_default().push(file.copy),
                    Err(e) => self.skip(&file.copy.path, e, size)?,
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
        let mut saved = lock(&self.saved);
        if saved.elapsed() > SAVE_EVERY {
            if let Err(e) = self.cache.save() {
                log::warn!("hashes not saved: {e}");
            }
            *saved = Instant::now();
        }
        Ok(())
    }

    /// A file that will not be read, or no further.
    fn done(&self, size: u64) {
        self.task.lower_total(size);
        self.task.add_files(1);
    }

    fn skip(&self, path: &str, reason: Error, size: u64) -> Result<()> {
        if is_fatal(reason.code) {
            return Err(reason);
        }
        self.done(size);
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
        if entry.kind != EntryKind::File || entry.size != size {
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

    fn content(&self, file: &File<'a>, size: u64) -> Result<[u8; 32]> {
        if let Some(hash) = file.hashes.content {
            self.done(size);
            return Ok(hash);
        }
        let _turn = self.turn(&file.place.disk)?;
        self.task.set_current(&*file.copy.path);
        let mut input = file.place.volume.open_read(&file.path)?;
        let mut hasher = blake3::Hasher::new();
        let mut block = vec![0; BLOCK];
        let mut done = 0;
        loop {
            self.task.check()?;
            let n = input.read(&mut block).map_err(|e| Error::from(e).at(&file.copy.path))?;
            if n == 0 {
                break;
            }
            done += n as u64;
            if done > size {
                break;
            }
            hasher.update(&block[..n]);
            self.task.add_bytes(n as u64);
        }
        if done != size {
            return Err(Error::new(ErrorCode::FileChanged, "the size changed while reading").at(&file.copy.path));
        }
        let hash = *hasher.finalize().as_bytes();
        let FileCopy { location, path, modified } = &file.copy;
        self.cache.put(location, path, size, *modified, Hashes { content: Some(hash), ..file.hashes });
        self.task.add_files(1);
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
