//! From the folder to the archive file.
use super::{
    ArchiveFormat, ManifestFile, entry_name, sevenz,
    stream::{Out, Source},
    walk::{FileItem, Tree, is_fatal, is_stored},
    zip,
};
use crate::{Error, ErrorCode, RelPath, Result, Skipped, Task, Volume, WriteStream};
use std::{
    collections::HashMap,
    io::{BufReader, Read},
    sync::{Mutex, MutexGuard},
};

/// Files up to this size are read by several threads, whole, before they are written.
const SMALL: u64 = 4 << 20;
const BATCH_FILES: usize = 4096;

pub(super) struct Packed {
    pub files: Vec<ManifestFile>,
    pub skipped: Vec<Skipped>,
}

pub(super) struct Meta<'a> {
    pub name: &'a str,
    pub modified: Option<i64>,
    pub size: u64,
    /// No use to compress it.
    pub stored: bool,
}

pub(super) struct Loaded<'a> {
    pub meta: Meta<'a>,
    pub data: Vec<u8>,
    hash: [u8; 32],
}

pub(super) trait Writer {
    /// How much to give at most to [`Writer::add_loaded`]: it is all in memory.
    fn batch_bytes(&self) -> u64;
    fn add_dir(&mut self, name: &str, modified: Option<i64>) -> Result<()>;
    fn add_loaded(&mut self, files: Vec<Loaded<'_>>) -> Result<()>;
    /// When it fails because of `data`, the archive goes on without this file.
    fn add_stream(&mut self, meta: &Meta<'_>, data: &mut dyn Read) -> Result<()>;
    fn finish(self: Box<Self>) -> Result<()>;
}

pub(super) fn write(
    vol: &dyn Volume,
    stream: Box<dyn WriteStream>,
    parent: &RelPath,
    tree: &Tree,
    format: ArchiveFormat,
    task: &Task,
) -> Result<Packed> {
    let out = Out::new(stream, task);
    let work = || {
        let mut writer: Box<dyn Writer> = match format {
            ArchiveFormat::Zip => Box::new(zip::ZipFile::new(out.clone())),
            ArchiveFormat::SevenZ => Box::new(sevenz::SevenZFile::new(out.clone())?),
        };
        let bytes: u64 = tree.files.iter().map(|f| f.size).sum();
        let mut packer = Packer {
            vol,
            parent,
            task,
            out: &out,
            total: bytes.saturating_mul(2),
            files_total: tree.files.len() as u64,
            packed: Packed { files: Vec::with_capacity(tree.files.len()), skipped: Vec::new() },
        };
        match packer.run(&mut *writer, tree) {
            Ok(()) => writer.finish()?,
            Err(e) => {
                out.discard();
                return Err(e);
            }
        }
        out.finish()?;
        Ok(packer.packed)
    };
    work().map_err(|e| {
        out.discard();
        out.error().unwrap_or(e)
    })
}

struct Packer<'a> {
    vol: &'a dyn Volume,
    parent: &'a RelPath,
    task: &'a Task,
    out: &'a Out,
    total: u64,
    files_total: u64,
    packed: Packed,
}

enum Load<'a> {
    Done(Loaded<'a>),
    /// It grew since the folder was listed.
    TooBig,
    Failed(Error),
}

impl Packer<'_> {
    fn run(&mut self, writer: &mut dyn Writer, tree: &Tree) -> Result<()> {
        self.task.set_total(self.total, self.files_total);
        for (path, modified) in &tree.folders {
            writer.add_dir(entry_name(self.parent, path), *modified)?;
        }
        let mut batch: Vec<&FileItem> = Vec::new();
        let mut batch_bytes = 0;
        for file in &tree.files {
            if file.size > SMALL {
                self.stream(writer, file)?;
                continue;
            }
            if batch_bytes + file.size > writer.batch_bytes() || batch.len() == BATCH_FILES {
                self.load(writer, std::mem::take(&mut batch))?;
                batch_bytes = 0;
            }
            batch_bytes += file.size;
            batch.push(file);
        }
        self.load(writer, batch)
    }

    fn load(&mut self, writer: &mut dyn Writer, batch: Vec<&FileItem>) -> Result<()> {
        let (vol, parent, task) = (self.vol, self.parent, self.task);
        let results = parallel(batch, |file| (file, load(vol, parent, file, task)));
        let mut loaded = Vec::with_capacity(results.len());
        for (file, (read, result)) in results {
            match result {
                Load::Done(data) => {
                    self.account(file, read, Ok(entry(file, &data.meta, data.hash)))?;
                    loaded.push(data);
                }
                Load::TooBig => self.stream(writer, file)?,
                Load::Failed(e) => self.account(file, read, Err(e))?,
            }
        }
        writer.add_loaded(loaded)
    }

    fn stream(&mut self, writer: &mut dyn Writer, file: &FileItem) -> Result<()> {
        self.task.set_current(file.path.as_str());
        let mut read = 0;
        let mut last_try = false;
        let result = loop {
            let mut source = match Source::open(self.vol, &file.path, self.task) {
                Ok(source) => source,
                Err(e) => break Err(e),
            };
            let meta = meta(self.parent, file, &source);
            let added = writer.add_stream(&meta, &mut BufReader::with_capacity(1 << 20, &mut source));
            read += source.read;
            if let Some(e) = self.out.error() {
                return Err(e);
            }
            match (added, source.error.take()) {
                (Ok(()), None) => break Ok(entry(file, &meta, source.hash())),
                (_, Some(e)) if e.code == ErrorCode::SourceChanged && !last_try => last_try = true,
                (_, Some(e)) => break Err(e),
                (Err(e), None) => return Err(e),
            }
        };
        self.account(file, read, result)
    }

    /// Records a file that is in the archive, or why it is not. `read` bytes were counted
    /// for it: the total is corrected when this is not what was expected.
    fn account(&mut self, file: &FileItem, read: u64, result: Result<ManifestFile>) -> Result<()> {
        let to_verify = result.as_ref().map_or(0, |entry| entry.size);
        let total = (self.total + read + to_verify).saturating_sub(file.size.saturating_mul(2));
        if total != self.total {
            self.total = total;
            self.task.set_total(total, self.files_total);
        }
        self.task.add_files(1);
        match result {
            Ok(entry) => self.packed.files.push(entry),
            Err(e) if is_fatal(&e) => return Err(e),
            Err(reason) => self.packed.skipped.push(Skipped { path: file.path.to_string(), reason }),
        }
        Ok(())
    }
}

/// Reads a small file, twice if it changed the first time. Also returns the bytes read.
///
/// Nothing that outlives the batch is allocated here: small blocks kept among the large
/// ones that are freed would keep that memory from being used again.
fn load<'a>(vol: &dyn Volume, parent: &RelPath, file: &'a FileItem, task: &Task) -> (u64, Load<'a>) {
    task.set_current(file.path.as_str());
    let mut read = 0;
    let mut last_try = false;
    loop {
        let mut source = match Source::open(vol, &file.path, task) {
            Ok(source) if source.size > SMALL => return (read, Load::TooBig),
            Ok(source) => source,
            Err(e) => return (read, Load::Failed(e)),
        };
        let mut data = Vec::new();
        // One more byte, for the read that finds the end.
        let result = data
            .try_reserve_exact(source.size as usize + 1)
            .map_err(std::io::Error::other)
            .and_then(|()| source.read_to_end(&mut data));
        read += source.read;
        match result {
            Ok(_) => {
                let (meta, hash) = (meta(parent, file, &source), source.hash());
                return (read, Load::Done(Loaded { meta, data, hash }));
            }
            Err(e) => {
                let e = Error::from(e);
                if e.code != ErrorCode::SourceChanged || last_try {
                    return (read, Load::Failed(e));
                }
                last_try = true;
            }
        }
    }
}

fn meta<'a>(parent: &RelPath, file: &'a FileItem, source: &Source) -> Meta<'a> {
    Meta {
        name: entry_name(parent, &file.path),
        modified: source.modified,
        size: source.size,
        stored: is_stored(&file.path),
    }
}

fn entry(file: &FileItem, meta: &Meta, blake3: [u8; 32]) -> ManifestFile {
    ManifestFile { path: file.path.clone(), size: meta.size, modified: meta.modified, blake3 }
}

pub(super) fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get()).min(8)
}

/// Applies `f` on several threads. Results are in the order of `items`.
pub(super) fn parallel<T: Send, R: Send>(items: Vec<T>, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let workers = threads().min(items.len());
    let todo = Mutex::new(items.into_iter().enumerate());
    let done = Mutex::new(HashMap::new());
    let work = || {
        loop {
            let Some((i, item)) = lock(&todo).next() else { break };
            let result = f(item);
            lock(&done).insert(i, result);
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..workers {
            // If the system refuses a thread, the others do its share.
            if std::thread::Builder::new().spawn_scoped(scope, work).is_err() {
                work();
                break;
            }
        }
    });
    let mut done: Vec<_> = done.into_inner().unwrap_or_else(|e| e.into_inner()).into_iter().collect();
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, result)| result).collect()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
