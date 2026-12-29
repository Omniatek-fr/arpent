//! Reading ahead and writing behind: several requests travel at the same time, otherwise
//! each block would wait for the answer to the previous one.
use super::{
    error::{DEFERRED, from_io},
    link::{FLUSH_LIMIT, Link, Pending, REQUEST_LIMIT, request, start, within},
};
use crate::{Error, ErrorCode, Result, WriteStream};
use ::smb::{File, GetLen, ReadAt};
use futures_util::{FutureExt, TryFutureExt};
use std::{
    collections::VecDeque,
    io::{self, Read, Seek, SeekFrom, Write},
    ops::Range,
    sync::Arc,
    time::Duration,
};

const BLOCK: usize = 1 << 20;
const AT_ONCE: usize = 4;
/// First block after a jump: the caller may only want a few bytes there.
const SMALL_BLOCK: usize = 128 << 10;
/// How long dropping a stream may wait. The file has to be closed for its folder to be
/// deleted or renamed.
const CLOSE_LIMIT: Duration = Duration::from_secs(5);

fn block_size(negotiated: u32) -> usize {
    BLOCK.min(negotiated as usize).max(4096)
}

fn seek(pos: u64, end: u64, to: SeekFrom) -> io::Result<u64> {
    match to {
        SeekFrom::Start(n) => Some(n),
        SeekFrom::Current(d) => pos.checked_add_signed(d),
        SeekFrom::End(d) => end.checked_add_signed(d),
    }
    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "position before the start of the file"))
}

/// The size is the one at opening time: what is appended later is not read.
pub(super) struct Reader {
    file: Arc<File>,
    link: Arc<Link>,
    size: u64,
    pos: u64,
    block: usize,
    /// How many blocks to have in `blocks`: grows while the reading is sequential.
    window: usize,
    /// Asked for or received, in order and contiguous. The first one holds `pos`.
    blocks: VecDeque<Block>,
    /// End of the last block asked for.
    asked: u64,
}

struct Block {
    range: Range<u64>,
    data: Data,
}
enum Data {
    Coming(Pending<Vec<u8>>),
    /// Shorter than the range if the file is.
    Here(Vec<u8>),
    Lost,
}

impl Reader {
    pub fn new(file: File, link: Arc<Link>) -> Self {
        // Does not wait: the size came with the opening.
        let size = file.get_len().now_or_never().and_then(|r| r.ok()).unwrap_or(0);
        let block = block_size(link.max_read());
        Self { file: Arc::new(file), link, size, pos: 0, block, window: AT_ONCE, blocks: VecDeque::new(), asked: 0 }
    }

    fn ask(&mut self) -> Result<()> {
        while self.blocks.front().is_some_and(|b| !b.range.contains(&self.pos)) {
            self.blocks.pop_front();
        }
        if self.blocks.is_empty() && self.asked != self.pos {
            self.asked = self.pos;
            self.window = 1;
        }
        // One more than the window: the first block is being consumed.
        while self.blocks.len() <= self.window && self.asked < self.size {
            let len = if self.window == 1 { self.block.min(SMALL_BLOCK) } else { self.block };
            let range = self.asked..(self.asked + len as u64).min(self.size);
            self.asked = range.end;
            let data = Data::Coming(start(read_block(self.file.clone(), range.clone()))?);
            self.blocks.push_back(Block { range, data });
            if self.window == 1 {
                break;
            }
        }
        Ok(())
    }

    fn read_some(&mut self, buf: &mut [u8]) -> Result<usize> {
        if buf.is_empty() || self.pos >= self.size {
            return Ok(0);
        }
        self.ask()?;
        let Some(first) = self.blocks.front_mut() else { return Ok(0) };
        if let Data::Coming(_) = first.data
            && let Data::Coming(pending) = std::mem::replace(&mut first.data, Data::Lost)
        {
            match self.link.observe(pending.wait()) {
                Ok(bytes) => first.data = Data::Here(bytes),
                Err(e) => {
                    self.blocks.clear();
                    self.asked = self.pos;
                    return Err(e);
                }
            }
        }
        let Data::Here(bytes) = &first.data else { return Ok(0) };
        let rest = bytes.get((self.pos - first.range.start) as usize..).unwrap_or_default();
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        self.pos += n as u64;
        if self.pos == first.range.end {
            self.blocks.pop_front();
            self.window = (self.window * 2).min(AT_ONCE);
        }
        Ok(n)
    }
}

async fn read_block(file: Arc<File>, range: Range<u64>) -> Result<Vec<u8>> {
    let mut data = vec![0; (range.end - range.start) as usize];
    let mut got = 0;
    while got < data.len() {
        match request(file.read_at(&mut data[got..], range.start + got as u64)).await? {
            0 => break,
            n => got += n,
        }
    }
    data.truncate(got);
    Ok(data)
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        Ok(self.read_some(buf)?)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.pos = seek(self.pos, self.size, to)?;
        Ok(self.pos)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        close_now(self.file.clone(), VecDeque::new());
    }
}

pub(super) struct Writer {
    file: Arc<File>,
    link: Arc<Link>,
    block: usize,
    /// Not sent yet; starts at `start` in the file.
    buffer: Vec<u8>,
    start: u64,
    pos: u64,
    end: u64,
    sent: VecDeque<(Range<u64>, Pending<()>)>,
    /// After a failed write, the file is incomplete whatever happens next.
    failure: Option<Error>,
    closed: bool,
}

impl Writer {
    pub fn new(file: File, link: Arc<Link>) -> Self {
        Self {
            file: Arc::new(file),
            block: block_size(link.max_write()),
            link,
            buffer: Vec::new(),
            start: 0,
            pos: 0,
            end: 0,
            sent: VecDeque::new(),
            failure: None,
            closed: false,
        }
    }

    fn check(&self) -> Result<()> {
        self.failure.clone().map_or(Ok(()), Err)
    }

    fn write_some(&mut self, data: &[u8]) -> Result<usize> {
        self.check()?;
        let inside = |w: &Self| w.pos >= w.start && w.pos <= w.start + w.buffer.len() as u64;
        if !inside(self) || self.pos - self.start == self.block as u64 {
            self.send()?;
            self.start = self.pos;
        }
        let at = (self.pos - self.start) as usize;
        let n = data.len().min(self.block - at);
        let over = n.min(self.buffer.len() - at);
        self.buffer[at..at + over].copy_from_slice(&data[..over]);
        self.buffer.extend_from_slice(&data[over..n]);
        self.pos += n as u64;
        self.end = self.end.max(self.pos);
        Ok(n)
    }

    fn send(&mut self) -> Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let range = self.start..self.start + self.buffer.len() as u64;
        // The server may handle simultaneous requests in any order.
        let overlaps =
            |sent: &VecDeque<(Range<u64>, _)>| sent.iter().any(|(r, _)| r.start < range.end && range.start < r.end);
        while self.sent.len() >= AT_ONCE || overlaps(&self.sent) {
            self.wait_first()?;
        }
        let next = Vec::with_capacity(if self.buffer.len() == self.block { self.block } else { 0 });
        let data = std::mem::replace(&mut self.buffer, next);
        self.start = range.end;
        let pending = start(write_block(self.file.clone(), data, range.start))?;
        self.sent.push_back((range, pending));
        Ok(())
    }

    fn wait_first(&mut self) -> Result<()> {
        let Some((_, pending)) = self.sent.pop_front() else { return Ok(()) };
        self.link.observe(pending.wait()).inspect_err(|e| self.failure = Some(e.clone()))
    }

    fn drain(&mut self) -> Result<()> {
        self.check()?;
        self.send()?;
        while !self.sent.is_empty() {
            self.wait_first()?;
        }
        Ok(())
    }
}

async fn write_block(file: Arc<File>, data: Vec<u8>, at: u64) -> Result<()> {
    let mut data: Arc<[u8]> = data.into();
    let mut at = at;
    while !data.is_empty() {
        let n = within(REQUEST_LIMIT, file.write_block_zc(data.clone(), at, None).map_err(from_io)).await?;
        if n == 0 {
            return Err(Error::new(ErrorCode::Io, "the server writes nothing"));
        }
        at += n as u64;
        if n == data.len() {
            break;
        }
        data = data[n..].into();
    }
    Ok(())
}

impl Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(self.write_some(buf)?)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(self.drain()?)
    }
}

impl Seek for Writer {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.pos = seek(self.pos, self.end, to)?;
        Ok(self.pos)
    }
}

impl WriteStream for Writer {
    fn finish(mut self: Box<Self>) -> Result<()> {
        self.drain()?;
        let file = self.file.clone();
        let done = start(async move {
            // The caller may delete the source next: the data must be on the disk.
            within(FLUSH_LIMIT, file.flush().map_err(from_io)).await?;
            match request(file.close()).await {
                Err(e) if e.detail == DEFERRED => Ok(()),
                r => r,
            }
        })?
        .wait();
        self.closed = self.link.observe(done.clone()).is_ok();
        done
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if !self.closed {
            close_now(self.file.clone(), std::mem::take(&mut self.sent));
        }
    }
}

/// Waits for the requests under way, closes the file and only then returns, so that the
/// caller can delete it or its folder at once.
fn close_now(file: Arc<File>, sent: VecDeque<(Range<u64>, Pending<()>)>) {
    let limit = std::time::Instant::now() + CLOSE_LIMIT;
    for (_, pending) in sent {
        pending.wait_at_most(limit.saturating_duration_since(std::time::Instant::now()));
    }
    let closing = start(async move { request(file.close()).await });
    if let Ok(pending) = closing {
        pending.wait_at_most(limit.saturating_duration_since(std::time::Instant::now()));
    }
}
