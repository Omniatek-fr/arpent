//! What takes the space: scan of a volume, folder sizes, content of a folder.
//!
//! [`scan()`] fills a [`ScanTree`], an arena with one 56-byte node per file and folder.
//! Paths given to and returned by the queries are paths of the volume, even when only a
//! folder was scanned.
use crate::{EntryKind, Error, ErrorCode, RelPath, Result, Skipped, Task, Volume};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
};

mod category;
mod contents;
mod files;
mod store;
#[cfg(test)]
mod tests;
mod walk;

pub use category::{Category, category_of};
pub use contents::{Contents, Part, Shelf};
pub(crate) use files::Filter;
pub use files::KnownFile;
pub use walk::{LOCAL_THREADS, NETWORK_THREADS, default_exclusions, scan};

/// How many examples of unreadable folders are kept.
const MAX_SKIPPED: usize = 100;

/// Node 0 is the scanned folder. It is nobody's child, so 0 also means "none" in
/// `first_child` and `next`.
#[derive(Debug, Clone, Copy)]
struct Node {
    /// Total under a folder. 0 for the second name of a file with several names.
    bytes: u64,
    /// Size of the content of a file, which can be more than the space it takes.
    size: u64,
    /// `NO_DATE` if unknown, and always for a folder.
    modified: i64,
    parent: u32,
    first_child: u32,
    next: u32,
    /// Regular files at or under this node.
    files: u32,
    /// Folders under this node.
    dirs: u32,
    name_at: u32,
    name_len: u16,
    kind: EntryKind,
    category: Category,
    flags: u8,
}

const NO_DATE: i64 = i64::MIN;

/// Folder that could not be listed.
const UNREADABLE: u8 = 1;
/// Folder left out on request: another file system is mounted there.
const EXCLUDED: u8 = 2;
/// File with several names, present in `ScanTree::links`.
const LINKED: u8 = 4;
/// Only set on `LINKED` nodes, while they are being removed.
const DEAD: u8 = 8;

#[derive(Debug, Clone, Copy)]
struct Link {
    id: (u64, u64),
    node: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanInfo {
    /// Milliseconds since 1970-01-01 UTC.
    pub finished_at: i64,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub unreadable: u64,
}

/// What a folder holds, at any depth. A file is `files: 1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileHit {
    pub path: String,
    pub size: u64,
    pub modified: Option<i64>,
    pub category: Category,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryStat {
    pub category: Category,
    pub bytes: u64,
    pub files: u64,
}

/// Result of a scan.
///
/// A file with several names (hard links) counts its bytes once, under one of its names,
/// and counts as a file under each. Links and special files are known but count for
/// nothing.
#[derive(Debug)]
pub struct ScanTree {
    root: RelPath,
    exclude: Vec<RelPath>,
    finished_at: i64,
    nodes: Vec<Node>,
    names: String,
    links: Vec<Link>,
    unreadable: u64,
    skipped: Vec<Skipped>,
    /// False if it was saved before sizes were: `Node::size` is then `Node::bytes`.
    sized: bool,
    /// Nodes that are no longer attached to the tree.
    garbage: usize,
}

impl ScanTree {
    fn new(root: RelPath, exclude: Vec<RelPath>, kind: EntryKind) -> Result<Self> {
        let mut tree = Self {
            exclude,
            finished_at: 0,
            nodes: Vec::new(),
            names: String::new(),
            links: Vec::new(),
            unreadable: 0,
            skipped: Vec::new(),
            sized: true,
            garbage: 0,
            root,
        };
        let name = tree.root.file_name().unwrap_or_default().to_owned();
        tree.push(0, &name, kind)?;
        Ok(tree)
    }

    /// Adds a node without size in front of its siblings.
    fn push(&mut self, parent: u32, name: &str, kind: EntryKind) -> Result<u32> {
        let name = &name[..name.floor_char_boundary(u16::MAX as usize)];
        let too_many = |_| Error::new(ErrorCode::Unsupported, "too many files for one scan");
        let index = u32::try_from(self.nodes.len()).map_err(too_many)?;
        let name_at = u32::try_from(self.names.len()).map_err(too_many)?;
        self.names.push_str(name);
        self.nodes.push(Node {
            bytes: 0,
            size: 0,
            modified: NO_DATE,
            parent,
            first_child: 0,
            next: 0,
            files: 0,
            dirs: 0,
            name_at,
            name_len: name.len() as u16,
            kind,
            category: Category::Other,
            flags: 0,
        });
        if index != 0 {
            self.attach(parent, index);
        }
        Ok(index)
    }

    fn node(&self, i: u32) -> &Node {
        &self.nodes[i as usize]
    }
    fn node_mut(&mut self, i: u32) -> &mut Node {
        &mut self.nodes[i as usize]
    }
    fn name(&self, n: &Node) -> &str {
        &self.names[n.name_at as usize..][..n.name_len as usize]
    }
    fn child_nodes(&self, dir: u32) -> impl Iterator<Item = u32> {
        let some = |i: u32| (i != 0).then_some(i);
        std::iter::successors(some(self.node(dir).first_child), move |&i| some(self.node(i).next))
    }

    /// `top` and everything under it, a folder before its content.
    fn walk(&self, top: u32) -> impl Iterator<Item = u32> {
        std::iter::successors(Some(top), move |&at| {
            let mut at = at;
            if self.node(at).first_child != 0 {
                return Some(self.node(at).first_child);
            }
            while at != top {
                let n = self.node(at);
                if n.next != 0 {
                    return Some(n.next);
                }
                at = n.parent;
            }
            None
        })
    }

    fn path_of(&self, mut i: u32) -> String {
        let mut names = Vec::new();
        while i != 0 {
            let n = self.node(i);
            names.push(self.name(n));
            i = n.parent;
        }
        if !self.root.is_root() {
            names.push(self.root.as_str());
        }
        names.reverse();
        names.join("/")
    }

    fn find(&self, path: &RelPath) -> Option<u32> {
        if !path.is_within(&self.root) {
            return None;
        }
        path.components().skip(self.root.components().count()).try_fold(0, |dir, name| {
            self.child_nodes(dir).find(|&i| {
                let n = self.node(i);
                n.name_len as usize == name.len() && self.name(n) == name
            })
        })
    }

    /// The scanned folder.
    pub fn root(&self) -> &RelPath {
        &self.root
    }

    pub fn info(&self) -> ScanInfo {
        let t = self.totals(0);
        ScanInfo {
            finished_at: self.finished_at,
            files: t.files,
            dirs: t.dirs,
            bytes: t.bytes,
            unreadable: self.unreadable,
        }
    }

    /// Examples of folders that could not be read. Not saved with the tree.
    pub fn skipped(&self) -> &[Skipped] {
        &self.skipped
    }

    fn totals(&self, i: u32) -> Totals {
        let n = self.node(i);
        Totals { bytes: n.bytes, files: n.files.into(), dirs: n.dirs.into() }
    }

    pub fn lookup(&self, path: &RelPath) -> Option<Totals> {
        self.find(path).map(|i| self.totals(i))
    }

    /// Totals of the folders directly in `path`, by name. A folder that could not be read
    /// or was left out is absent: its total is not known. `None` if `path` is unknown.
    pub fn children(&self, path: &RelPath) -> Option<HashMap<String, Totals>> {
        let known = |n: &Node| n.kind == EntryKind::Dir && n.flags & (UNREADABLE | EXCLUDED) == 0;
        let dir = self.find(path)?;
        Some(
            self.child_nodes(dir)
                .filter(|&i| known(self.node(i)))
                .map(|i| (self.name(self.node(i)).to_owned(), self.totals(i)))
                .collect(),
        )
    }

    /// The `count` biggest files under `path`, biggest first.
    pub fn top_files(&self, path: &RelPath, count: usize) -> Vec<FileHit> {
        let Some(top) = self.find(path) else { return Vec::new() };
        let mut best = BinaryHeap::new();
        for i in self.walk(top) {
            let n = self.node(i);
            if n.kind != EntryKind::File || n.bytes == 0 {
                continue;
            }
            if best.len() < count {
                best.push(Reverse((n.bytes, i)));
            } else if best.peek().is_some_and(|Reverse(least)| (n.bytes, i) > *least) {
                best.pop();
                best.push(Reverse((n.bytes, i)));
            }
        }
        let mut hits: Vec<_> = best
            .into_iter()
            .map(|Reverse((size, i))| {
                let n = self.node(i);
                let modified = (n.modified != NO_DATE).then_some(n.modified);
                FileHit { path: self.path_of(i), size, modified, category: n.category }
            })
            .collect();
        hits.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
        hits
    }

    /// Categories present under `path`, biggest first.
    pub fn by_category(&self, path: &RelPath) -> Vec<CategoryStat> {
        let Some(top) = self.find(path) else { return Vec::new() };
        let mut stats = Category::ALL.map(|category| CategoryStat { category, bytes: 0, files: 0 });
        for i in self.walk(top) {
            let n = self.node(i);
            if n.kind == EntryKind::File {
                let s = &mut stats[n.category as usize];
                s.bytes = s.bytes.saturating_add(n.bytes);
                s.files += 1;
            }
        }
        let mut stats: Vec<_> = stats.into_iter().filter(|s| s.files > 0).collect();
        stats.sort_by_key(|s| Reverse(s.bytes));
        stats
    }

    /// Forgets a file or a folder that was deleted. False if it is unknown or is the
    /// scanned folder itself.
    pub fn remove(&mut self, path: &RelPath) -> bool {
        let Some(top) = self.find(path).filter(|&i| i != 0) else { return false };
        self.detach(top);

        let mut dead = Vec::new();
        let mut count = 0;
        let mut unreadable = 0;
        for i in self.walk(top) {
            count += 1;
            let flags = self.node(i).flags;
            unreadable += u64::from(flags & UNREADABLE != 0);
            if flags & LINKED != 0 {
                dead.push(i);
            }
        }
        self.garbage += count;
        self.unreadable -= unreadable;
        self.skipped.retain(|s| !within(&s.path, path));

        if !dead.is_empty() {
            for i in dead {
                self.node_mut(i).flags |= DEAD;
            }
            // The space is still used if the file has another name elsewhere.
            let mut orphans = HashMap::new();
            let nodes = &self.nodes;
            self.links.retain(|l| {
                let n = &nodes[l.node as usize];
                if n.flags & DEAD != 0 && n.bytes > 0 {
                    orphans.insert(l.id, n.bytes);
                }
                n.flags & DEAD == 0
            });
            for k in 0..self.links.len() {
                let link = self.links[k];
                if let Some(bytes) = orphans.remove(&link.id) {
                    self.node_mut(link.node).bytes = bytes;
                    self.change_ancestors(link.node, |n| n.bytes = n.bytes.saturating_add(bytes));
                }
            }
        }
        self.compact_if_needed();
        true
    }

    /// Follows a rename or a move inside the volume. False if `from` or the parent of `to`
    /// is unknown: then use [`ScanTree::remove`] and [`ScanTree::rescan`].
    pub fn rename(&mut self, from: &RelPath, to: &RelPath) -> bool {
        let Some(name) = to.file_name().filter(|n| n.len() <= u16::MAX as usize) else { return false };
        let Some(parent_path) = to.parent() else { return false };
        let is_dir = |i: &u32| self.node(*i).kind == EntryKind::Dir;
        if to.is_within(from)
            || from.is_within(to)
            || *from == self.root
            || self.find(from).is_none()
            || self.find(&parent_path).filter(is_dir).is_none()
        {
            return false;
        }
        self.remove(to);
        // Only now: `remove` may have renumbered the nodes.
        let (Some(node), Some(parent)) = (self.find(from), self.find(&parent_path)) else { return false };
        let Ok(name_at) = u32::try_from(self.names.len()) else { return false };
        self.detach(node);
        self.names.push_str(name);
        let category = category_of(name);
        let n = self.node_mut(node);
        n.name_at = name_at;
        n.name_len = name.len() as u16;
        if n.kind == EntryKind::File {
            n.category = category;
        }
        self.attach(parent, node);
        self.add_to_ancestors(node);
        self.skipped.retain(|s| !within(&s.path, from));
        true
    }

    /// Makes the tree match the storage at `path`, file or folder, new, changed or gone.
    /// The parent of `path` must be known. On error the tree is unchanged.
    ///
    /// This borrows the tree for the whole listing; to keep it readable meanwhile, call
    /// [`scan()`] on `path` then [`ScanTree::insert_subtree`].
    pub fn rescan(&mut self, vol: &dyn Volume, path: &RelPath, threads: usize, task: &Task) -> Result<()> {
        match scan(vol, path, &self.exclude, threads, task) {
            Ok(sub) => self.insert_subtree(sub),
            Err(e) if e.code == ErrorCode::NotFound && *path != self.root => {
                self.remove(path);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// Puts the result of a more recent scan of one item in its place, whether or not it
    /// was known. `info().finished_at` stays the date of the whole scan.
    pub fn insert_subtree(&mut self, mut sub: ScanTree) -> Result<()> {
        if sub.root == self.root {
            *self = sub;
            return Ok(());
        }
        let path = sub.root.clone();
        let unknown = || Error::new(ErrorCode::NotFound, "the parent folder was not scanned").at(&path);
        let parent_path = path.parent().ok_or_else(unknown)?;
        self.find(&parent_path).filter(|&i| self.node(i).kind == EntryKind::Dir).ok_or_else(unknown)?;
        let fits = |a: usize, b: usize| u32::try_from(a + b).is_ok();
        if !fits(self.nodes.len(), sub.nodes.len()) || !fits(self.names.len(), sub.names.len()) {
            return Err(Error::new(ErrorCode::Unsupported, "too many files for one scan"));
        }
        self.remove(&path);
        let parent = self.find(&parent_path).ok_or_else(unknown)?;

        if !sub.links.is_empty() {
            let counted: HashSet<_> = self.links.iter().filter(|l| self.node(l.node).bytes > 0).map(|l| l.id).collect();
            for k in 0..sub.links.len() {
                let link = sub.links[k];
                let bytes = sub.node(link.node).bytes;
                if bytes > 0 && counted.contains(&link.id) {
                    sub.node_mut(link.node).bytes = 0;
                    sub.change_ancestors(link.node, |n| n.bytes -= bytes);
                }
            }
        }

        let base = self.nodes.len() as u32;
        let names_base = self.names.len() as u32;
        let shift = |i: u32| if i == 0 { 0 } else { i + base };
        self.names.push_str(&sub.names);
        self.nodes.extend(sub.nodes.iter().map(|n| Node {
            parent: n.parent + base,
            first_child: shift(n.first_child),
            next: shift(n.next),
            name_at: n.name_at + names_base,
            ..*n
        }));
        self.links.extend(sub.links.iter().map(|l| Link { id: l.id, node: l.node + base }));
        self.attach(parent, base);
        self.add_to_ancestors(base);
        self.garbage += sub.garbage;
        self.unreadable += sub.unreadable;
        self.skipped.extend(sub.skipped);
        self.skipped.truncate(MAX_SKIPPED);
        self.compact_if_needed();
        Ok(())
    }

    /// Puts a node in the list of its parent, without counting it there.
    fn attach(&mut self, parent: u32, i: u32) {
        let next = std::mem::replace(&mut self.node_mut(parent).first_child, i);
        let n = self.node_mut(i);
        n.parent = parent;
        n.next = next;
    }

    /// Takes a node out of its parent, totals included. It is not the scanned folder.
    fn detach(&mut self, i: u32) {
        let Node { parent, next, bytes, files, dirs, kind, .. } = *self.node(i);
        let dirs = dirs + u32::from(kind == EntryKind::Dir);
        self.change_ancestors(i, |n| {
            n.bytes = n.bytes.saturating_sub(bytes);
            n.files -= files;
            n.dirs -= dirs;
        });
        let previous = self.child_nodes(parent).take_while(|&c| c != i).last();
        match previous {
            Some(p) => self.node_mut(p).next = next,
            None => self.node_mut(parent).first_child = next,
        }
    }

    fn add_to_ancestors(&mut self, i: u32) {
        let Node { bytes, files, dirs, kind, .. } = *self.node(i);
        let dirs = dirs + u32::from(kind == EntryKind::Dir);
        self.change_ancestors(i, |n| {
            n.bytes = n.bytes.saturating_add(bytes);
            n.files += files;
            n.dirs += dirs;
        });
    }

    fn change_ancestors(&mut self, mut i: u32, change: impl Fn(&mut Node)) {
        while i != 0 {
            i = self.node(i).parent;
            change(self.node_mut(i));
        }
    }

    /// Computes the totals of all folders. Every node must come after its parent, which
    /// is so in a tree that was just built.
    fn sum_up(&mut self) {
        for i in (1..self.nodes.len()).rev() {
            let n = self.nodes[i];
            let p = &mut self.nodes[n.parent as usize];
            p.bytes = p.bytes.saturating_add(n.bytes);
            p.files += n.files;
            p.dirs += n.dirs + u32::from(n.kind == EntryKind::Dir);
        }
    }

    /// All nodes in use, level by level: the children of a folder follow each other.
    fn by_level(&self) -> Vec<u32> {
        let mut order = Vec::with_capacity(self.nodes.len() - self.garbage);
        order.push(0);
        let mut at = 0;
        while let Some(&i) = order.get(at) {
            order.extend(self.child_nodes(i));
            at += 1;
        }
        order
    }

    fn compact_if_needed(&mut self) {
        if self.garbage < 10_000 || self.garbage < self.nodes.len() / 3 {
            return;
        }
        let order = self.by_level();
        let mut new_index = vec![0u32; self.nodes.len()];
        for (new, &old) in order.iter().enumerate() {
            new_index[old as usize] = new as u32;
        }
        let mut names = String::new();
        let nodes = order
            .iter()
            .map(|&old| {
                let n = self.node(old);
                let name_at = names.len() as u32;
                names.push_str(self.name(n));
                Node {
                    parent: new_index[n.parent as usize],
                    first_child: new_index[n.first_child as usize],
                    next: new_index[n.next as usize],
                    name_at,
                    ..*n
                }
            })
            .collect();
        for l in &mut self.links {
            l.node = new_index[l.node as usize];
        }
        self.nodes = nodes;
        self.names = names;
        self.garbage = 0;
    }
}

/// [`RelPath::is_within`] for a path that may hold names that are not addressable.
pub(crate) fn within(path: &str, dir: &RelPath) -> bool {
    if dir.is_root() {
        return true;
    }
    path.strip_prefix(dir.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}
