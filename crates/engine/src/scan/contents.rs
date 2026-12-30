//! What a folder holds, one level at a time: a shelf for each item, and on it the items one
//! level below.
use super::{Category, Node, ScanTree};
use crate::{EntryKind, RelPath};
use serde::Serialize;
use std::cmp::Reverse;

/// More shelves than this end in one shelf for all the others.
const MAX_SHELVES: usize = 1000;
/// Items told apart on one shelf.
const MAX_PARTS: usize = 24;

/// `Contents` in `api.ts`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contents {
    pub bytes: u64,
    pub files: u64,
    /// Biggest first; the grouped one is last.
    pub shelves: Vec<Shelf>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shelf {
    #[serde(flatten)]
    pub item: Part,
    /// Files under a folder; items of a grouped shelf.
    pub files: u64,
    /// Biggest first. Empty for a file.
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    /// Empty for grouped items.
    pub name: String,
    /// For grouped items, the folder that holds them.
    pub path: String,
    pub kind: EntryKind,
    pub size: u64,
    /// For a folder, what takes the most space in it.
    pub category: Category,
    pub grouped: bool,
}

impl ScanTree {
    /// `None` if `path` is unknown or is not a folder.
    pub fn contents(&self, path: &RelPath) -> Option<Contents> {
        let top = self.find(path).filter(|&i| self.node(i).kind == EntryKind::Dir)?;
        let totals = self.totals(top);
        let mut children = self.by_size(top);
        let rest = children.split_off(children.len().min(MAX_SHELVES));
        let mut shelves: Vec<Shelf> = children
            .into_iter()
            .map(|i| Shelf { item: self.part(i), files: self.totals(i).files, parts: self.parts(i) })
            .collect();
        if !rest.is_empty() {
            shelves.push(Shelf { files: rest.len() as u64, item: self.group(top, &rest), parts: Vec::new() });
        }
        Some(Contents { bytes: totals.bytes, files: totals.files, shelves })
    }

    fn by_size(&self, dir: u32) -> Vec<u32> {
        let mut children: Vec<u32> = self.child_nodes(dir).collect();
        children.sort_by(|&a, &b| {
            let (x, y) = (self.node(a), self.node(b));
            Reverse(x.bytes).cmp(&Reverse(y.bytes)).then_with(|| self.name(x).cmp(self.name(y)))
        });
        children
    }

    fn parts(&self, dir: u32) -> Vec<Part> {
        if self.node(dir).kind != EntryKind::Dir {
            return Vec::new();
        }
        let mut children = self.by_size(dir);
        children.retain(|&i| self.node(i).bytes > 0);
        let rest = children.split_off(children.len().min(MAX_PARTS));
        let mut parts: Vec<Part> = children.into_iter().map(|i| self.part(i)).collect();
        if !rest.is_empty() {
            parts.push(self.group(dir, &rest));
        }
        parts
    }

    fn part(&self, i: u32) -> Part {
        let n = self.node(i);
        Part {
            name: self.name(n).to_owned(),
            path: self.path_of(i),
            kind: n.kind,
            size: n.bytes,
            category: self.main_category(i, n),
            grouped: false,
        }
    }

    fn group(&self, dir: u32, items: &[u32]) -> Part {
        Part {
            name: String::new(),
            path: self.path_of(dir),
            kind: EntryKind::File,
            size: items.iter().fold(0, |sum, &i| sum.saturating_add(self.node(i).bytes)),
            category: Category::Other,
            grouped: true,
        }
    }

    fn main_category(&self, i: u32, n: &Node) -> Category {
        if n.kind != EntryKind::Dir {
            return n.category;
        }
        let mut bytes = [0u64; Category::ALL.len()];
        for n in self.walk(i).map(|i| self.node(i)).filter(|n| n.kind == EntryKind::File) {
            bytes[n.category as usize] = bytes[n.category as usize].saturating_add(n.bytes);
        }
        // The first one if several are equal, for a stable colour.
        let most = (0..bytes.len()).max_by_key(|&c| (bytes[c], Reverse(c))).unwrap_or_default();
        if bytes[most] == 0 { Category::Other } else { Category::ALL[most] }
    }
}
