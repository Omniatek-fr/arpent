//! The files of a scan, one by one, for the search of duplicates.
use super::{EXCLUDED, LINKED, NO_DATE, Node, ScanTree, UNREADABLE};
use crate::{Entry, EntryKind, RelPath, Result};
use std::collections::HashMap;

/// A file as it was when scanned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownFile {
    pub path: String,
    /// Of the content, whatever space it takes.
    pub size: u64,
    pub modified: Option<i64>,
}

/// Which files are worth looking at.
pub struct Filter<'a> {
    pub min_size: u64,
    /// By name: whether to look into a folder.
    pub enter: &'a dyn Fn(&str) -> bool,
    /// By name.
    pub take: &'a dyn Fn(&str) -> bool,
}

impl ScanTree {
    /// False for a scan saved by a version that did not know the size of the content of files,
    /// only the space they take.
    pub fn has_sizes(&self) -> bool {
        self.sized
    }

    /// Whether the content of this folder was read.
    pub fn is_read(&self, folder: &RelPath) -> bool {
        let read = |n: &Node| n.kind == EntryKind::Dir && n.flags & (UNREADABLE | EXCLUDED) == 0;
        self.find(folder).is_some_and(|i| read(self.node(i)))
    }

    /// Everything directly in a folder, by name. True for a file with several names.
    pub fn names(&self, folder: &RelPath) -> Option<HashMap<String, bool>> {
        let dir = self.find(folder)?;
        let nodes = self.child_nodes(dir).map(|i| self.node(i));
        Some(nodes.map(|n| (self.name(n).to_owned(), n.flags & LINKED != 0)).collect())
    }

    /// Makes the files directly in a folder match its listing, in one pass however many changed.
    /// Folders and files with several names are left as they are.
    pub fn update_files(&mut self, folder: &RelPath, entries: &[Entry]) -> Result<()> {
        let Some(dir) = self.find(folder).filter(|&i| self.node(i).kind == EntryKind::Dir) else { return Ok(()) };
        let is_plain = |e: &&Entry| e.kind != EntryKind::Dir && e.hard_link.is_none() && e.addressable;
        let mut listed: HashMap<&str, &Entry> = entries.iter().filter(is_plain).map(|e| (e.name.as_str(), e)).collect();
        let (mut gone_files, mut gone_bytes) = (0, 0u64);
        let mut kept = Vec::new();
        let children: Vec<u32> = self.child_nodes(dir).collect();
        for i in children {
            let (n, name) = (self.node(i), self.name(self.node(i)));
            let is_other = n.kind == EntryKind::Dir || n.flags & LINKED != 0;
            // A name with this character may be the approximation of one that is not Unicode.
            let is_same = listed.get(name).map_or(name.contains('\u{FFFD}'), |e| {
                let size = if e.kind == EntryKind::File { (e.size, e.on_disk) } else { (0, 0) };
                (n.kind, n.size, n.bytes, n.modified) == (e.kind, size.0, size.1, e.modified.unwrap_or(NO_DATE))
            });
            if is_other || is_same {
                listed.remove(name);
                kept.push(i);
            } else {
                gone_files += n.files;
                gone_bytes = gone_bytes.saturating_add(n.bytes);
                self.garbage += 1;
            }
        }
        self.node_mut(dir).first_child = 0;
        for i in kept.into_iter().rev() {
            self.attach(dir, i);
        }
        let (mut new_files, mut new_bytes) = (0, 0u64);
        let mut result = Ok(());
        for entry in listed.into_values() {
            let node = match self.push(dir, &entry.name, entry.kind) {
                Ok(node) => node,
                Err(e) => {
                    result = Err(e);
                    break;
                }
            };
            self.describe(node, entry);
            new_files += self.node(node).files;
            new_bytes = new_bytes.saturating_add(self.node(node).bytes);
        }
        let mut i = dir;
        loop {
            let n = self.node_mut(i);
            n.files = n.files - gone_files + new_files;
            n.bytes = n.bytes.saturating_sub(gone_bytes).saturating_add(new_bytes);
            if i == 0 {
                break;
            }
            i = n.parent;
        }
        self.compact_if_needed();
        result
    }

    /// Leaves out the files whose deletion would free nothing: those with several names, and
    /// those that are only in the cloud, which reading would download.
    fn each_file(&self, folder: &RelPath, filter: &Filter, mut found: impl FnMut(u32, &Node)) {
        let Some(top) = self.find(folder) else { return };
        let mut folders = vec![top];
        while let Some(dir) = folders.pop() {
            for i in self.child_nodes(dir) {
                let n = self.node(i);
                let wanted = n.size >= filter.min_size && n.bytes > 0 && n.flags & LINKED == 0;
                if n.kind == EntryKind::Dir && (filter.enter)(self.name(n)) {
                    folders.push(i);
                } else if n.kind == EntryKind::File && wanted && (filter.take)(self.name(n)) {
                    found(i, n);
                }
            }
        }
    }

    pub(crate) fn file_sizes(&self, folder: &RelPath, filter: &Filter, mut found: impl FnMut(u64)) {
        self.each_file(folder, filter, |_, n| found(n.size));
    }

    pub(crate) fn files_of_size(
        &self,
        folder: &RelPath,
        filter: &Filter,
        wanted: impl Fn(u64) -> bool,
        mut found: impl FnMut(KnownFile),
    ) {
        self.each_file(folder, filter, |i, n| {
            if wanted(n.size) {
                let modified = (n.modified != NO_DATE).then_some(n.modified);
                found(KnownFile { path: self.path_of(i), size: n.size, modified });
            }
        });
    }

    /// Files at any depth under each of the folders. `None` for a folder that is not known.
    pub(crate) fn count_files(&self, folders: &[RelPath], filter: &Filter) -> Vec<Option<u64>> {
        let places: Vec<Option<u32>> = folders.iter().map(|f| self.find(f)).collect();
        let mut counts: HashMap<u32, u64> = places.iter().flatten().map(|&i| (i, 0)).collect();
        self.each_file(&self.root, filter, |mut i, _| {
            while i != 0 {
                i = self.node(i).parent;
                if let Some(count) = counts.get_mut(&i) {
                    *count += 1;
                }
            }
        });
        places.into_iter().map(|i| i.and_then(|i| counts.get(&i).copied())).collect()
    }
}
