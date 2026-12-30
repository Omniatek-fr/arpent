//! What was set aside, from where, and which copy was kept.
//!
//! One file per batch, one JSON value per line, only ever added to. The moves are written
//! before they are done: after a power cut, whether one was done is seen on the disk itself.
use super::FileCopy;
use crate::{Error, ErrorCode, LocationId, RelPath, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

/// Files set aside in one go, in one folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub id: String,
    pub location: LocationId,
    /// Folder that holds the files, in the location.
    pub folder: String,
    /// Milliseconds since 1970-01-01 UTC.
    pub at: i64,
    /// Files that are still aside.
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub size: u64,
    pub modified: Option<i64>,
    pub from: RelPath,
    pub to: RelPath,
    pub keep: FileCopy,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Line {
    Batch {
        location: LocationId,
        folder: RelPath,
        at: i64,
    },
    /// The items are numbered in this order.
    Add(Item),
    /// Not aside any more, or never was.
    Gone(usize),
    /// The copy that was kept was set aside in its turn, and this one was kept.
    Keep(usize, FileCopy),
}

pub struct Journal {
    file: PathBuf,
    out: Option<File>,
    pub id: String,
    pub location: LocationId,
    pub folder: RelPath,
    pub at: i64,
    items: Vec<Option<Item>>,
    /// Those that were created in `folder`, itself included.
    pub folders: BTreeSet<RelPath>,
}

impl Journal {
    /// Writes nothing before [`Journal::add`].
    pub fn new(home: &Path, id: &str, location: &str, folder: RelPath, at: i64) -> Self {
        Self {
            file: file_of(home, id),
            out: None,
            id: id.to_owned(),
            location: location.to_owned(),
            folders: BTreeSet::from([folder.clone()]),
            folder,
            at,
            items: Vec::new(),
        }
    }

    pub fn load(file: &Path) -> Result<Self> {
        let damaged = || Error::new(ErrorCode::Io, "damaged journal").at(file.display());
        let id = file.file_stem().and_then(|s| s.to_str()).ok_or_else(damaged)?.to_owned();
        // A power cut can leave anything at the end.
        let text = fs::read(file)?;
        let text = String::from_utf8_lossy(&text);
        let mut lines = text.lines().filter_map(|l| serde_json::from_str::<Line>(l).ok());
        let Some(Line::Batch { location, folder, at }) = lines.next() else { return Err(damaged()) };
        let mut journal = Self::new(file.parent().unwrap_or(Path::new("")), &id, &location, folder, at);
        for line in lines {
            journal.apply(line);
        }
        Ok(journal)
    }

    fn apply(&mut self, line: Line) {
        match line {
            Line::Batch { .. } => {}
            Line::Add(item) => {
                let above = std::iter::successors(item.to.parent(), RelPath::parent);
                self.folders.extend(above.take_while(|f| f.is_within(&self.folder)));
                self.items.push(Some(item));
            }
            Line::Gone(n) => {
                if let Some(item) = self.items.get_mut(n) {
                    *item = None;
                }
            }
            Line::Keep(n, copy) => {
                if let Some(Some(item)) = self.items.get_mut(n) {
                    item.keep = copy;
                }
            }
        }
    }

    fn write(&mut self, lines: Vec<Line>, sync: bool) -> Result<()> {
        let mut text = Vec::new();
        let mut out = match self.out.take() {
            Some(out) => out,
            None => {
                let mut out = OpenOptions::new().read(true).append(true).create(true).open(&self.file)?;
                if out.seek(SeekFrom::End(0))? == 0 {
                    let head =
                        Line::Batch { location: self.location.clone(), folder: self.folder.clone(), at: self.at };
                    serde_json::to_writer(&mut text, &head).map_err(std::io::Error::other)?;
                    text.push(b'\n');
                } else {
                    // After a line that was cut short.
                    let mut last = [0];
                    out.seek(SeekFrom::End(-1))?;
                    out.read_exact(&mut last)?;
                    if last != *b"\n" {
                        text.push(b'\n');
                    }
                }
                out
            }
        };
        for line in &lines {
            serde_json::to_writer(&mut text, line).map_err(std::io::Error::other)?;
            text.push(b'\n');
        }
        out.write_all(&text)?;
        if sync {
            out.sync_all()?;
        }
        self.out = Some(out);
        lines.into_iter().for_each(|l| self.apply(l));
        Ok(())
    }

    /// Announces moves, for good once this returns. Gives the number of the first one.
    pub fn add(&mut self, items: Vec<Item>) -> Result<usize> {
        let first = self.items.len();
        self.write(items.into_iter().map(Line::Add).collect(), true)?;
        Ok(first)
    }
    pub fn gone(&mut self, numbers: impl IntoIterator<Item = usize>) -> Result<()> {
        let lines: Vec<Line> = numbers.into_iter().map(Line::Gone).collect();
        if lines.is_empty() { Ok(()) } else { self.write(lines, false) }
    }
    /// `old` is not in place any more, but `new` is the same.
    pub fn keep_instead(&mut self, old: (&str, &RelPath), new: &FileCopy) -> Result<()> {
        let is_old = |i: &Item| i.keep.location == old.0 && i.keep.path == old.1.as_str();
        let lines: Vec<Line> =
            self.aside().filter(|(_, i)| is_old(i)).map(|(n, _)| Line::Keep(n, new.clone())).collect();
        if lines.is_empty() { Ok(()) } else { self.write(lines, true) }
    }

    /// Items still aside, with their number.
    pub fn aside(&self) -> impl Iterator<Item = (usize, &Item)> {
        self.items.iter().enumerate().filter_map(|(n, i)| Some((n, i.as_ref()?)))
    }
    pub fn is_empty(&self) -> bool {
        self.aside().next().is_none()
    }

    pub fn batch(&self) -> Batch {
        let (files, bytes) = self.aside().fold((0, 0u64), |(n, bytes), (_, i)| (n + 1, bytes.saturating_add(i.size)));
        Batch {
            id: self.id.clone(),
            location: self.location.clone(),
            folder: self.folder.to_string(),
            at: self.at,
            files,
            bytes,
        }
    }

    pub fn delete(mut self) -> Result<()> {
        // Windows does not delete a file that is open.
        self.out = None;
        match fs::remove_file(&self.file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

pub fn file_of(home: &Path, id: &str) -> PathBuf {
    home.join(format!("{id}.jsonl"))
}
