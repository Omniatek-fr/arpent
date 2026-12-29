//! Reads the finished archive back from the storage.
use super::{ArchiveFormat, ManifestFile, entry_name, sevenz, stream::In, walk::Tree, zip};
use crate::{Error, ErrorCode, RelPath, Result, Task, Volume};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
};

/// Compares the entries of an archive with what must be there, each exactly once.
pub(super) struct Checker<'a> {
    files: HashMap<&'a str, &'a ManifestFile>,
    folders: HashSet<&'a str>,
    task: &'a Task,
    buf: Vec<u8>,
}

impl Checker<'_> {
    pub fn folder(&mut self, name: &str) -> Result<()> {
        if self.folders.remove(name) { Ok(()) } else { Err(failed(format!("unexpected folder {name:?}"))) }
    }

    pub fn file(&mut self, name: &str, data: &mut dyn Read) -> Result<()> {
        let expected = self.files.remove(name).ok_or_else(|| failed(format!("unexpected file {name:?}")))?;
        self.task.set_current(name);
        let mut hasher = blake3::Hasher::new();
        let mut size = 0;
        loop {
            self.task.check()?;
            let n = data.read(&mut self.buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&self.buf[..n]);
            size += n as u64;
            self.task.add_bytes(n as u64);
        }
        if size != expected.size || hasher.finalize() != expected.blake3 {
            return Err(failed(format!("{name:?} differs from the source")));
        }
        Ok(())
    }

    fn finish(self) -> Result<()> {
        match self.files.keys().chain(self.folders.iter()).next() {
            Some(name) => Err(failed(format!("{name:?} is missing"))),
            None => Ok(()),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn verify(
    vol: &dyn Volume,
    archive: &RelPath,
    size: u64,
    parent: &RelPath,
    tree: &Tree,
    files: &[ManifestFile],
    format: ArchiveFormat,
    task: &Task,
) -> Result<()> {
    let mut checker = Checker {
        files: files.iter().map(|f| (entry_name(parent, &f.path), f)).collect(),
        folders: tree.folders.iter().map(|(path, _)| entry_name(parent, path)).collect(),
        task,
        buf: vec![0; 256 << 10],
    };
    let (stream, read_error) = In::new(vol.open_read(archive)?, size, task);
    let result = match format {
        ArchiveFormat::Zip => zip::read_all(stream, &mut checker),
        ArchiveFormat::SevenZ => sevenz::read_all(stream, &mut checker),
    };
    result.and_then(|()| checker.finish()).map_err(|e| match read_error.borrow_mut().take() {
        // The storage failed: say so rather than accuse the archive.
        Some(storage) => storage,
        None if matches!(e.code, ErrorCode::Cancelled | ErrorCode::VerificationFailed) => e,
        None => failed(e.detail),
    })
}

fn failed(detail: String) -> Error {
    Error::new(ErrorCode::VerificationFailed, detail)
}
