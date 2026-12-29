//! Streams between the volumes and the archive crates.
//!
//! Those crates wrap I/O errors in their own types, sometimes as plain text. The streams
//! therefore keep the first error they met, with its [`ErrorCode`].
use crate::{EntryKind, Error, ErrorCode, ReadStream, RelPath, Result, Task, Volume, WriteStream};
use std::{
    cell::RefCell,
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    rc::Rc,
};

const BUFFER: usize = 1 << 20;

/// The archive being written. Clones share the same file: one goes to the archive crate,
/// the other stays with us.
#[derive(Clone)]
pub(super) struct Out(Rc<RefCell<OutState>>);

struct OutState {
    /// `None` after an error or [`Out::discard`]. Writing then does nothing and succeeds, so
    /// that a crate that finishes its file when dropped stays quiet.
    stream: Option<BufWriter<Box<dyn WriteStream>>>,
    pos: u64,
    end: u64,
    error: Option<Error>,
    task: Task,
}

impl Out {
    pub fn new(stream: Box<dyn WriteStream>, task: &Task) -> Self {
        let stream = Some(BufWriter::with_capacity(BUFFER, stream));
        Self(Rc::new(RefCell::new(OutState { stream, pos: 0, end: 0, error: None, task: task.clone() })))
    }

    pub fn error(&self) -> Option<Error> {
        self.0.borrow().error.clone()
    }

    /// Closes the file, which will be removed.
    pub fn discard(&self) {
        self.0.borrow_mut().close();
    }

    /// Goes after everything written so far. A file abandoned half-way can leave bytes
    /// after the current position, and an archive must not end with them.
    pub fn skip_leftovers(&mut self) -> io::Result<()> {
        self.seek(SeekFrom::End(0)).map(drop)
    }

    pub fn finish(&self) -> Result<()> {
        let mut state = self.0.borrow_mut();
        if let Some(e) = &state.error {
            return Err(e.clone());
        }
        let Some(stream) = state.stream.take() else {
            return Err(Error::new(ErrorCode::Io, "the archive was abandoned"));
        };
        stream.into_inner().map_err(|e| e.into_error())?.finish()
    }
}

impl OutState {
    fn close(&mut self) {
        if let Some(stream) = self.stream.take() {
            // Without `into_parts`, dropping would write the buffer.
            drop(stream.into_parts());
        }
    }

    fn attempt(&mut self, f: impl FnOnce(&mut BufWriter<Box<dyn WriteStream>>) -> io::Result<()>) -> io::Result<()> {
        let Some(stream) = &mut self.stream else { return Ok(()) };
        let result = self.task.check().and_then(|()| f(stream).map_err(Error::from));
        result.map_err(|e| {
            self.close();
            self.error.get_or_insert(e).clone().into()
        })
    }
}

impl Write for Out {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut state = self.0.borrow_mut();
        state.attempt(|s| s.write_all(buf))?;
        state.pos += buf.len() as u64;
        state.end = state.end.max(state.pos);
        Ok(buf.len())
    }

    /// The archive crates flush after each entry. Only [`Out::finish`] matters.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Out {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let mut state = self.0.borrow_mut();
        let to = target(to, state.pos, state.end)?;
        if to != state.pos {
            state.attempt(|s| s.seek(SeekFrom::Start(to)).map(drop))?;
            state.pos = to;
        }
        Ok(to)
    }
}

fn target(to: SeekFrom, pos: u64, end: u64) -> io::Result<u64> {
    match to {
        SeekFrom::Start(n) => Some(n),
        SeekFrom::Current(n) => pos.checked_add_signed(n),
        SeekFrom::End(n) => end.checked_add_signed(n),
    }
    .ok_or_else(|| io::ErrorKind::InvalidInput.into())
}

/// The archive being read back. Unlike `BufReader`, it keeps its buffer when a seek stays
/// inside: ZIP reading seeks several times for each entry.
pub(super) struct In {
    stream: Box<dyn ReadStream>,
    stream_pos: u64,
    size: u64,
    pos: u64,
    buf: Vec<u8>,
    buf_start: u64,
    error: Rc<RefCell<Option<Error>>>,
    task: Task,
}

impl In {
    /// Also returns the place where the first read error is kept.
    pub fn new(stream: Box<dyn ReadStream>, size: u64, task: &Task) -> (Self, Rc<RefCell<Option<Error>>>) {
        let error = Rc::new(RefCell::new(None));
        let task = task.clone();
        let read = Self { stream, stream_pos: 0, size, pos: 0, buf: Vec::new(), buf_start: 0, error, task };
        let error = read.error.clone();
        (read, error)
    }

    fn fill(&mut self) -> io::Result<()> {
        self.task.check()?;
        if self.stream_pos != self.pos {
            self.stream_pos = self.stream.seek(SeekFrom::Start(self.pos))?;
        }
        self.buf.resize(BUFFER, 0);
        let read = read_some(&mut self.stream, &mut self.buf);
        self.buf.truncate(*read.as_ref().unwrap_or(&0));
        self.buf_start = self.pos;
        self.stream_pos += read? as u64;
        Ok(())
    }
}

impl Read for In {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let buffered = self.buf_start..self.buf_start + self.buf.len() as u64;
        if !buffered.contains(&self.pos) {
            self.fill().map_err(|e| {
                let e = Error::from(e);
                self.error.borrow_mut().get_or_insert(e).clone()
            })?;
        }
        let rest = &self.buf[(self.pos - self.buf_start) as usize..];
        let n = rest.len().min(out.len());
        out[..n].copy_from_slice(&rest[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for In {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.pos = target(to, self.pos, self.size)?;
        Ok(self.pos)
    }
}

fn read_some(stream: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        match stream.read(buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            other => return other,
        }
    }
}

/// A file of the source while it goes into the archive: hashes it, counts it, and fails
/// instead of ending if the file changed since it was opened. A crate that sees the end
/// of the file has therefore received exactly what the storage describes.
pub(super) struct Source<'a> {
    vol: &'a dyn Volume,
    path: &'a RelPath,
    stream: Box<dyn ReadStream>,
    hasher: blake3::Hasher,
    task: &'a Task,
    ended: bool,
    pub size: u64,
    pub modified: Option<i64>,
    pub read: u64,
    pub error: Option<Error>,
}

impl<'a> Source<'a> {
    pub fn open(vol: &'a dyn Volume, path: &'a RelPath, task: &'a Task) -> Result<Self> {
        let entry = vol.stat(path)?;
        if entry.kind != EntryKind::File {
            return Err(changed(path));
        }
        Ok(Self {
            stream: vol.open_read(path)?,
            hasher: blake3::Hasher::new(),
            ended: false,
            size: entry.size,
            modified: entry.modified,
            read: 0,
            error: None,
            vol,
            path,
            task,
        })
    }

    /// Only meaningful once the end was reached.
    pub fn hash(&self) -> [u8; 32] {
        self.hasher.finalize().into()
    }

    fn next(&mut self, buf: &mut [u8]) -> Result<usize> {
        self.task.check()?;
        let n = read_some(&mut self.stream, buf).map_err(|e| Error::from(e).at(self.path))?;
        self.read += n as u64;
        self.task.add_bytes(n as u64);
        if self.read > self.size {
            return Err(changed(self.path));
        }
        if n == 0 {
            let now = self.vol.stat(self.path)?;
            if self.read != self.size
                || (now.kind, now.size, now.modified) != (EntryKind::File, self.size, self.modified)
            {
                return Err(changed(self.path));
            }
            self.ended = true;
        }
        self.hasher.update(&buf[..n]);
        Ok(n)
    }
}

impl Read for Source<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.ended || buf.is_empty() {
            return Ok(0);
        }
        self.next(buf).map_err(|e| self.error.insert(e).clone().into())
    }
}

fn changed(path: &RelPath) -> Error {
    Error::new(ErrorCode::SourceChanged, "the file changed while it was read").at(path)
}
