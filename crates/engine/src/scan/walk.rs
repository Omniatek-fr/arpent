use super::{Category, EXCLUDED, LINKED, Link, MAX_SKIPPED, NO_DATE, ScanTree, UNREADABLE, category_of};
use crate::{Entry, EntryKind, Error, ErrorCode, RelPath, Result, Skipped, Task, Volume};
use std::{
    collections::HashSet,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::{Condvar, Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

/// Folders listed at the same time on a share, where most of the time is waiting for
/// answers.
pub const NETWORK_THREADS: usize = 8;
pub const LOCAL_THREADS: usize = 4;

struct State {
    tree: ScanTree,
    /// Folders to list. Last in, first out: the queue stays short on a big tree.
    queue: Vec<u32>,
    listing: usize,
    stop: Option<Error>,
    /// Files with several names already counted.
    counted: HashSet<(u64, u64)>,
}

/// Lists everything under `root` with `threads` threads. `root` may also be a file, which
/// gives a tree of one node.
///
/// The folders in `exclude` (paths of the volume) are not entered: see
/// [`default_exclusions`]. A folder that cannot be read is counted and passed over; the
/// error is returned only for `root` itself or when the storage is unreachable.
/// Cancellation takes effect once the listings in progress have returned.
pub fn scan(vol: &dyn Volume, root: &RelPath, exclude: &[RelPath], threads: usize, task: &Task) -> Result<ScanTree> {
    task.check()?;
    let top = if root.is_root() { None } else { Some(vol.stat(root)?) };
    let kind = top.as_ref().map_or(EntryKind::Dir, |e| e.kind);
    let mut state = State {
        tree: ScanTree::new(root.clone(), exclude.to_vec(), kind)?,
        queue: Vec::new(),
        listing: 0,
        stop: None,
        counted: HashSet::new(),
    };
    match top {
        Some(entry) if kind != EntryKind::Dir => {
            state.measure(0, &entry);
            task.add_files(1);
            task.add_bytes(state.tree.nodes[0].bytes);
        }
        _ => state.queue.push(0),
    }

    let excluded: HashSet<&RelPath> = exclude.iter().collect();
    let pool = Pool { vol, task, excluded, state: Mutex::new(state), changed: Condvar::new() };
    std::thread::scope(|s| {
        for _ in 1..threads.clamp(1, 64) {
            // Fewer threads than wanted is only slower.
            if std::thread::Builder::new().name("scan".into()).spawn_scoped(s, || pool.work()).is_err() {
                break;
            }
        }
        pool.work();
    });

    let state = pool.state.into_inner().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = state.stop {
        return Err(e);
    }
    let mut tree = state.tree;
    tree.sum_up();
    tree.nodes.shrink_to_fit();
    tree.names.shrink_to_fit();
    tree.finished_at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    Ok(tree)
}

struct Pool<'a> {
    vol: &'a dyn Volume,
    task: &'a Task,
    excluded: HashSet<&'a RelPath>,
    state: Mutex<State>,
    changed: Condvar,
}

impl Pool<'_> {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn work(&self) {
        while let Some((dir, path)) = self.next_dir() {
            let outcome = self.list(&path);
            let mut state = self.lock();
            let added = match outcome {
                Ok(None) => {
                    state.tree.node_mut(dir).flags |= EXCLUDED;
                    Ok(())
                }
                Ok(Some(ref entries)) => state.add(dir, entries, self.task),
                Err(e) if dir == 0 || matches!(e.code, ErrorCode::Unreachable | ErrorCode::Cancelled) => Err(e),
                Err(e) => {
                    state.unreadable(dir, e);
                    Ok(())
                }
            };
            if let Err(e) = added {
                state.stop.get_or_insert(e);
            }
            state.listing -= 1;
            drop(state);
            self.changed.notify_all();
        }
    }

    /// Waits for a folder to list. `None` when the scan is over.
    fn next_dir(&self) -> Option<(u32, String)> {
        let mut state = self.lock();
        loop {
            if state.stop.is_some() {
                return None;
            }
            if let Some(dir) = state.queue.pop() {
                state.listing += 1;
                return Some((dir, state.tree.path_of(dir)));
            }
            if state.listing == 0 {
                return None;
            }
            state = self.changed.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// `None` for an excluded folder.
    fn list(&self, path: &str) -> Result<Option<Vec<Entry>>> {
        self.task.check()?;
        let path = RelPath::parse(path)?;
        if self.excluded.contains(&path) {
            return Ok(None);
        }
        self.task.set_current(path.as_str());
        // A panic here would leave the other threads waiting for ever.
        catch_unwind(AssertUnwindSafe(|| self.vol.list(&path)))
            .unwrap_or_else(|_| Err(Error::new(ErrorCode::Io, "internal error while listing")))
            .map(Some)
    }
}

impl State {
    fn add(&mut self, dir: u32, entries: &[Entry], task: &Task) -> Result<()> {
        let (mut files, mut bytes) = (0, 0);
        for entry in entries {
            // `/` in a name would make another path of it.
            let clean = !entry.name.contains(['/', '\0']);
            let node = if clean {
                self.tree.push(dir, &entry.name, entry.kind)?
            } else {
                self.tree.push(dir, &entry.name.replace(['/', '\0'], "\u{FFFD}"), entry.kind)?
            };
            if entry.kind != EntryKind::Dir {
                self.measure(node, entry);
                files += 1;
                bytes += self.tree.node(node).bytes;
            } else if clean && entry.addressable {
                self.queue.push(node);
            } else {
                self.unreadable(node, Error::new(ErrorCode::InvalidName, "the name is not valid Unicode"));
            }
        }
        task.add_files(files);
        task.add_bytes(bytes);
        Ok(())
    }

    fn measure(&mut self, node: u32, entry: &Entry) {
        self.tree.describe(node, entry);
        if let Some(id) = entry.hard_link.filter(|_| entry.kind == EntryKind::File) {
            let n = self.tree.node_mut(node);
            n.flags |= LINKED;
            if !self.counted.insert(id) {
                n.bytes = 0;
            }
            self.tree.links.push(Link { id, node });
        }
    }

    fn unreadable(&mut self, dir: u32, reason: Error) {
        let tree = &mut self.tree;
        tree.node_mut(dir).flags |= UNREADABLE;
        tree.unreadable += 1;
        if tree.skipped.len() < MAX_SKIPPED {
            tree.skipped.push(Skipped { path: tree.path_of(dir), reason });
        }
    }
}

impl ScanTree {
    /// Writes in a node what the listing says of it, except its other names.
    pub(super) fn describe(&mut self, node: u32, entry: &Entry) {
        let n = self.node_mut(node);
        n.modified = entry.modified.unwrap_or(NO_DATE);
        if entry.kind != EntryKind::File {
            return;
        }
        n.files = 1;
        n.bytes = entry.on_disk;
        n.size = entry.size;
        n.category = category_of(&entry.name);
        // `.ts` is TypeScript, but also what television recorders write.
        if n.category == Category::Code && entry.size > 32 << 20 && entry.name.to_ascii_lowercase().ends_with(".ts") {
            n.category = Category::Video;
        }
    }
}

/// The mount points strictly under `root_path`, relative to it: other disks, network
/// mounts and virtual file systems such as `/proc`. Empty when the system does not tell.
pub fn default_exclusions(root_path: &Path) -> Vec<RelPath> {
    #[cfg(target_os = "linux")]
    {
        let root = root_path.canonicalize().unwrap_or_else(|_| root_path.to_owned());
        match std::fs::read("/proc/self/mountinfo") {
            Ok(table) => mounts_under(&table, &root),
            Err(e) => {
                log::warn!("mount points unknown: {e}");
                Vec::new()
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = root_path;
        Vec::new()
    }
}

/// Format: proc_pid_mountinfo(5). The mount point is the fifth field, with space, tab,
/// newline and backslash written as `\ooo`.
#[cfg(target_os = "linux")]
pub(super) fn mounts_under(table: &[u8], root: &Path) -> Vec<RelPath> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let mut found: Vec<RelPath> = table
        .split(|&b| b == b'\n')
        .filter_map(|line| line.split(|&b| b == b' ').nth(4))
        .filter_map(|field| {
            let mut path = Vec::with_capacity(field.len());
            let mut rest = field;
            while let Some((&b, tail)) = rest.split_first() {
                let code = tail.first_chunk::<3>().filter(|c| b == b'\\' && c.iter().all(|d| (b'0'..b'8').contains(d)));
                match code {
                    Some(c) => {
                        path.push(c.iter().fold(0u8, |n, d| n.wrapping_mul(8).wrapping_add(d - b'0')));
                        rest = &tail[3..];
                    }
                    None => {
                        path.push(b);
                        rest = tail;
                    }
                }
            }
            let under = Path::new(OsStr::from_bytes(&path)).strip_prefix(root).ok()?.to_str()?;
            RelPath::parse(under).ok().filter(|p| !p.is_root())
        })
        .collect();
    found.sort();
    found.dedup();
    found
}
