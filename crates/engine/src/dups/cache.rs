//! Hashes of the files already read, so that a search can stop and go on another day.
//!
//! They only serve to propose: before anything is deleted, the files themselves are compared.
use crate::{Error, ErrorCode, Result};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::PathBuf,
    sync::{Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

const MAGIC: &[u8; 8] = b"ARPHASH1";
/// Path, size, date, day, ends, whether the content is known, content.
const RECORD: usize = 16 + 8 + 8 + 4 + 16 + 1 + 32;
const CHECKSUM: usize = 32;
/// Per location, about 40 MB. The biggest files, long to read again, are kept.
const MAX_RECORDS: usize = 500_000;
/// Forgotten when no search met the file for so long.
const MAX_DAYS: u32 = 180;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hashes {
    pub ends: [u8; 16],
    pub content: Option<[u8; 32]>,
}

#[derive(Clone, Copy)]
struct Record {
    size: u64,
    modified: i64,
    /// Of the last search that met this file.
    day: u32,
    hashes: Hashes,
}

#[derive(Default)]
struct Known {
    records: HashMap<[u8; 16], Record>,
    changed: bool,
}

pub struct HashCache {
    folder: PathBuf,
    locations: Mutex<HashMap<String, Known>>,
    saving: Mutex<()>,
}

impl HashCache {
    /// One file per location in `folder`. Damaged files are ignored.
    pub fn open(folder: PathBuf) -> Self {
        Self { folder, locations: Mutex::default(), saving: Mutex::default() }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Known>> {
        self.locations.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn file(&self, location: &str) -> PathBuf {
        self.folder.join(format!("{}.hash", &blake3::hash(location.as_bytes()).to_hex()[..16]))
    }

    fn with<T>(&self, location: &str, work: impl FnOnce(&mut Known) -> T) -> T {
        let mut locations = self.lock();
        if !locations.contains_key(location) {
            let records = fs::read(self.file(location)).ok().and_then(|data| decode(&data)).unwrap_or_default();
            locations.insert(location.to_owned(), Known { records, changed: false });
        }
        work(locations.get_mut(location).expect("just inserted"))
    }

    pub fn get(&self, location: &str, path: &str, size: u64, modified: Option<i64>) -> Option<Hashes> {
        let modified = modified?;
        self.with(location, |known| {
            let record = known.records.get_mut(&key(path)).filter(|r| r.size == size && r.modified == modified)?;
            if record.day != today() {
                record.day = today();
                known.changed = true;
            }
            Some(record.hashes)
        })
    }

    /// Without a date, nothing would tell that the file changed: it is not kept.
    pub fn put(&self, location: &str, path: &str, size: u64, modified: Option<i64>, hashes: Hashes) {
        let Some(modified) = modified else { return };
        self.with(location, |known| {
            known.records.insert(key(path), Record { size, modified, day: today(), hashes });
            known.changed = true;
        });
    }

    /// Writes what changed.
    pub fn save(&self) -> Result<()> {
        let _alone = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        let changed: Vec<(String, Vec<u8>)> = self
            .lock()
            .iter_mut()
            .filter(|(_, known)| known.changed)
            .map(|(location, known)| {
                known.changed = false;
                (location.clone(), encode(&mut known.records))
            })
            .collect();
        let mut result = Ok(());
        for (location, data) in changed {
            let file = self.file(&location);
            let temp = file.with_extension("part");
            let written = (|| {
                fs::create_dir_all(&self.folder)?;
                let mut out = fs::File::create(&temp)?;
                out.write_all(&data)?;
                out.sync_all()?;
                fs::rename(&temp, &file)
            })();
            if let Err(e) = written {
                let _ = fs::remove_file(&temp);
                self.with(&location, |known| known.changed = true);
                result = Err(Error::new(ErrorCode::Io, e.to_string()));
            }
        }
        result
    }

    /// Forgets a location.
    pub fn remove(&self, location: &str) {
        let _alone = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        self.lock().remove(location);
        let _ = fs::remove_file(self.file(location));
    }
}

/// No path is written on the disk.
fn key(path: &str) -> [u8; 16] {
    *blake3::hash(path.as_bytes()).as_bytes().first_chunk().expect("32 bytes")
}

fn today() -> u32 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| (d.as_secs() / 86_400) as u32)
}

fn encode(records: &mut HashMap<[u8; 16], Record>) -> Vec<u8> {
    let day = today();
    records.retain(|_, r| day.saturating_sub(r.day) <= MAX_DAYS);
    if records.len() > MAX_RECORDS {
        // With the key, so that exactly this many stay, and the same ones each time.
        let mut order: Vec<(u64, [u8; 16])> = records.iter().map(|(key, r)| (r.size, *key)).collect();
        let (_, least, _) = order.select_nth_unstable_by(MAX_RECORDS, |a, b| b.cmp(a));
        let least = *least;
        records.retain(|key, r| (r.size, *key) > least);
    }
    let mut out = Vec::with_capacity(MAGIC.len() + records.len() * RECORD + CHECKSUM);
    out.extend_from_slice(MAGIC);
    for (key, r) in records {
        out.extend_from_slice(key);
        out.extend_from_slice(&r.size.to_le_bytes());
        out.extend_from_slice(&r.modified.to_le_bytes());
        out.extend_from_slice(&r.day.to_le_bytes());
        out.extend_from_slice(&r.hashes.ends);
        out.push(r.hashes.content.is_some().into());
        out.extend_from_slice(&r.hashes.content.unwrap_or_default());
    }
    let sum = blake3::hash(&out);
    out.extend_from_slice(sum.as_bytes());
    out
}

fn decode(data: &[u8]) -> Option<HashMap<[u8; 16], Record>> {
    let (body, sum) = data.split_last_chunk::<CHECKSUM>()?;
    let records = body.strip_prefix(MAGIC)?;
    if blake3::hash(body).as_bytes() != sum || !records.len().is_multiple_of(RECORD) {
        return None;
    }
    let record = |r: &[u8; RECORD]| {
        let (key, r) = r.split_first_chunk::<16>()?;
        let (size, r) = r.split_first_chunk::<8>()?;
        let (modified, r) = r.split_first_chunk::<8>()?;
        let (day, r) = r.split_first_chunk::<4>()?;
        let (ends, r) = r.split_first_chunk::<16>()?;
        let (known, content) = r.split_first()?;
        let content = (*known == 1).then(|| content.first_chunk::<32>().copied()).flatten();
        let record = Record {
            size: u64::from_le_bytes(*size),
            modified: i64::from_le_bytes(*modified),
            day: u32::from_le_bytes(*day),
            hashes: Hashes { ends: *ends, content },
        };
        Some((*key, record))
    };
    records.as_chunks::<RECORD>().0.iter().map(record).collect()
}
