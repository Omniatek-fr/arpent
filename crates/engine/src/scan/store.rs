//! A scan on disk: magic number and version, then a gzip stream, whose checksum covers
//! everything. Numbers are LEB128. Nodes are written level by level, each folder with its
//! number of children, which is enough to rebuild the tree.
use super::{Category, LINKED, Link, ScanTree, UNREADABLE};
use crate::{EntryKind, Error, ErrorCode, RelPath, Result};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use std::{
    collections::VecDeque,
    io::{BufReader, BufWriter, Read, Write},
};

const MAGIC: &[u8; 8] = b"ARPSCAN\0";
const VERSION: u8 = 2;
/// Without the size of the content of the files.
const UNSIZED: u8 = 1;
/// Longest path accepted in the header.
const MAX_HEADER: u64 = 1 << 20;

impl ScanTree {
    pub fn save(&self, mut writer: impl Write) -> Result<()> {
        writer.write_all(MAGIC)?;
        writer.write_all(&[if self.sized { VERSION } else { UNSIZED }])?;
        let mut out = BufWriter::with_capacity(1 << 16, GzEncoder::new(writer, Compression::fast()));
        let mut buf = Vec::new();
        text(&mut buf, self.root.as_str());
        number(&mut buf, zigzag(self.finished_at));
        number(&mut buf, self.exclude.len() as u64);
        for path in &self.exclude {
            text(&mut buf, path.as_str());
        }
        out.write_all(&buf)?;

        let mut links: Vec<Link> = self.links.clone();
        links.sort_unstable_by_key(|l| l.node);
        for i in self.by_level() {
            let n = self.node(i);
            buf.clear();
            buf.push(n.flags | (n.kind as u8) << 4);
            text(&mut buf, self.name(n));
            if n.kind == EntryKind::Dir {
                number(&mut buf, self.child_nodes(i).count() as u64);
            } else {
                buf.push(n.category as u8);
                number(&mut buf, n.bytes);
                if self.sized {
                    number(&mut buf, n.size);
                }
                number(&mut buf, zigzag(n.modified));
            }
            if n.flags & LINKED != 0 {
                let id = links.binary_search_by_key(&i, |l| l.node).map_or((0, 0), |at| links[at].id);
                number(&mut buf, id.0);
                number(&mut buf, id.1);
            }
            out.write_all(&buf)?;
        }
        let gzip = out.into_inner().map_err(|e| e.into_error())?;
        gzip.finish()?.flush()?;
        Ok(())
    }

    /// Reads what [`ScanTree::save`] wrote. Damaged data is an error; memory stays in
    /// proportion to the data really present.
    pub fn load(mut reader: impl Read) -> Result<Self> {
        let mut start = [0; MAGIC.len() + 1];
        reader.read_exact(&mut start)?;
        let (magic, version) = start.split_at(MAGIC.len());
        if magic != MAGIC {
            return Err(damaged("not a saved scan"));
        }
        if version != [VERSION] && version != [UNSIZED] {
            return Err(Error::new(ErrorCode::Unsupported, "scan saved by another version"));
        }
        let mut input = Input {
            stream: BufReader::with_capacity(1 << 16, GzDecoder::new(BufReader::new(reader))),
            text: Vec::new(),
        };

        let root = RelPath::parse(input.text(MAX_HEADER)?)?;
        let finished_at = unzigzag(input.number()?);
        let mut exclude = Vec::new();
        for _ in 0..input.number()? {
            exclude.push(RelPath::parse(input.text(MAX_HEADER)?)?);
        }

        let mut tree = ScanTree::new(root, exclude, EntryKind::Dir)?;
        tree.nodes.clear();
        tree.names.clear();
        tree.finished_at = finished_at;
        tree.sized = version == [VERSION];
        // Folders whose children are not all read yet.
        let mut open: VecDeque<(u32, u64)> = VecDeque::new();
        input.node(&mut tree, 0, &mut open)?;
        while let Some((parent, children)) = open.pop_front() {
            for _ in 0..children {
                input.node(&mut tree, parent, &mut open)?;
            }
        }
        // Reading up to the end is what checks the checksum.
        if input.stream.read(&mut [0])? != 0 {
            return Err(damaged("unexpected data at the end"));
        }
        tree.sum_up();
        tree.nodes.shrink_to_fit();
        tree.names.shrink_to_fit();
        Ok(tree)
    }
}

fn damaged(what: &str) -> Error {
    Error::new(ErrorCode::Io, format!("damaged scan file: {what}"))
}

fn number(buf: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        buf.push(n as u8 | 0x80);
        n >>= 7;
    }
    buf.push(n as u8);
}
fn text(buf: &mut Vec<u8>, s: &str) {
    number(buf, s.len() as u64);
    buf.extend_from_slice(s.as_bytes());
}
fn zigzag(n: i64) -> u64 {
    (n << 1 ^ n >> 63) as u64
}
fn unzigzag(n: u64) -> i64 {
    (n >> 1) as i64 ^ -((n & 1) as i64)
}

struct Input<R> {
    stream: R,
    text: Vec<u8>,
}

impl<R: Read> Input<R> {
    fn byte(&mut self) -> Result<u8> {
        let mut b = [0];
        self.stream.read_exact(&mut b)?;
        Ok(b[0])
    }
    fn number(&mut self) -> Result<u64> {
        let mut n = 0;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            n |= u64::from(b & 0x7F) << shift;
            if b < 0x80 {
                return Ok(n);
            }
        }
        Err(damaged("number too long"))
    }
    /// `max` also bounds what a false length can allocate.
    fn text(&mut self, max: u64) -> Result<&str> {
        let len = self.number()?;
        if len > max {
            return Err(damaged("text too long"));
        }
        self.text.resize(len as usize, 0);
        self.stream.read_exact(&mut self.text)?;
        std::str::from_utf8(&self.text).map_err(|_| damaged("invalid text"))
    }

    fn node(&mut self, tree: &mut ScanTree, parent: u32, open: &mut VecDeque<(u32, u64)>) -> Result<()> {
        let head = self.byte()?;
        let kind = [EntryKind::File, EntryKind::Dir, EntryKind::Symlink, EntryKind::Other][usize::from(head >> 4 & 3)];
        let flags = head & 7;
        let name = self.text(u16::MAX.into())?;
        if name.contains(['/', '\0']) || flags & LINKED != 0 && kind != EntryKind::File {
            return Err(damaged("invalid entry"));
        }
        let node = tree.push(parent, name, kind)?;
        tree.node_mut(node).flags = flags;
        if kind == EntryKind::Dir {
            tree.unreadable += u64::from(flags & UNREADABLE != 0);
            match self.number()? {
                0 => {}
                count => open.push_back((node, count)),
            }
        } else {
            let category = self.byte()?;
            let sized = tree.sized;
            let n = tree.node_mut(node);
            n.category = *Category::ALL.get(usize::from(category)).ok_or_else(|| damaged("invalid entry"))?;
            n.files = u32::from(kind == EntryKind::File);
            n.bytes = self.number()?;
            n.size = if sized { self.number()? } else { n.bytes };
            n.modified = unzigzag(self.number()?);
        }
        if flags & LINKED != 0 {
            tree.links.push(Link { id: (self.number()?, self.number()?), node });
        }
        Ok(())
    }
}
