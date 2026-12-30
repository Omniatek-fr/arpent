//! The files of a scan, one by one, for the search of duplicates.
use super::{EXCLUDED, LINKED, NO_DATE, Node, ScanTree, UNREADABLE};
use crate::{EntryKind, RelPath};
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

    /// Everything directly in a folder, by name, with the space it takes.
    pub fn names(&self, folder: &RelPath) -> Option<HashMap<String, u64>> {
        let dir = self.find(folder)?;
        Some(self.child_nodes(dir).map(|i| self.node(i)).map(|n| (self.name(n).to_owned(), n.bytes)).collect())
    }

    /// The folders that were left out of the scan.
    pub fn exclusions(&self) -> &[RelPath] {
        &self.exclude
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
