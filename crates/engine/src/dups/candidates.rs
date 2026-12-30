//! What the scans already tell: only files of the same size can be the same.
use super::ASIDE_FOLDER;
use crate::{
    LocationId, RelPath, Volume,
    scan::{Filter, KnownFile, ScanTree, within},
};
use std::{cmp::Reverse, collections::HashMap};

/// A folder to search, in a location that was scanned.
pub struct Source<'a> {
    pub location: LocationId,
    pub volume: &'a dyn Volume,
    /// Sources with the same value are on the same disk.
    pub disk: String,
    pub tree: &'a ScanTree,
    pub folder: RelPath,
}

#[derive(Debug, Clone, Copy)]
pub struct Params {
    pub min_size: u64,
    /// Also compare files that are on different disks.
    pub across: bool,
}

/// Files of one size, which could be copies of each other.
pub(super) struct Class {
    pub size: u64,
    /// Location and path.
    pub files: Vec<(LocationId, String)>,
    /// Those of the same locations that are not searched. One of them can be the file to which
    /// a link among `files` leads.
    pub around: Vec<(LocationId, String)>,
}

/// To give to [`super::search()`]. Holds no scan: these can change during the search.
pub struct Candidates(pub(super) Vec<Class>);

/// Trash and snapshots: nothing in there can be set aside, and it goes away by itself.
fn enter(name: &str) -> bool {
    const LEFT_OUT: [&str; 12] = [
        ASIDE_FOLDER,
        "$RECYCLE.BIN",
        "RECYCLER",
        "System Volume Information",
        ".Trash",
        ".Trashes",
        "#recycle",
        "@Recycle",
        ".recycle",
        "#snapshot",
        ".snapshot",
        ".zfs",
    ];
    !LEFT_OUT.iter().any(|known| known.eq_ignore_ascii_case(name))
        && !name.starts_with(".Trash-")
        && name != ".snapshots"
        // The real name is not valid Unicode: no way to go there.
        && !name.contains('\u{FFFD}')
}

/// Whether duplicates are searched in this folder.
pub fn is_searched(folder: &RelPath) -> bool {
    folder.components().all(enter)
}

fn filter<T>(volume: &dyn Volume, min_size: u64, ask: impl FnOnce(&Filter) -> T) -> T {
    let take = |name: &str| !name.contains('\u{FFFD}') && !volume.is_alias(name);
    let enter = |name: &str| enter(name) && !volume.is_alias(name);
    // Empty files are all the same, and free nothing.
    ask(&Filter { min_size: min_size.max(1), enter: &enter, take: &take })
}

impl Candidates {
    /// Those with the most to gain first.
    pub fn new(sources: &[Source], params: Params) -> Self {
        let sources: Vec<&Source> = sources.iter().filter(|s| is_searched(&s.folder)).collect();
        // A folder inside another one would show its files twice.
        let is_repeated = |i: usize| {
            let s = sources[i];
            sources.iter().enumerate().any(|(j, other)| {
                let inside = other.location == s.location && s.folder.is_within(&other.folder);
                j != i && inside && (s.folder != other.folder || j < i)
            })
        };
        let sources: Vec<&Source> = (0..sources.len()).filter(|&i| !is_repeated(i)).map(|i| sources[i]).collect();
        let mut disks: Vec<&str> = sources.iter().map(|s| s.disk.as_str()).collect();
        disks.sort_unstable();
        disks.dedup();
        let disk = |s: &Source| if params.across { 0 } else { disks.binary_search(&s.disk.as_str()).unwrap_or(0) };
        let mut counts: Vec<HashMap<u64, u32>> = vec![HashMap::new(); disks.len()];
        for s in &sources {
            let here = &mut counts[disk(s)];
            filter(s.volume, params.min_size, |f| {
                s.tree.file_sizes(&s.folder, f, |size| *here.entry(size).or_default() += 1)
            });
        }
        counts.iter_mut().for_each(|c| c.retain(|_, count| *count > 1));

        let mut classes: HashMap<(usize, u64), Class> = HashMap::new();
        for s in &sources {
            let disk = disk(s);
            let mut add = |file: KnownFile| {
                let class = classes.entry((disk, file.size));
                let class = class.or_insert_with(|| Class { size: file.size, files: Vec::new(), around: Vec::new() });
                class.files.push((s.location.clone(), file.path));
            };
            let wanted = |size| counts[disk].contains_key(&size);
            filter(s.volume, params.min_size, |f| s.tree.files_of_size(&s.folder, f, wanted, &mut add));
        }
        // Everything else in these locations, trash included: a link can lead there.
        for (i, s) in sources.iter().enumerate() {
            if sources[..i].iter().any(|other| other.location == s.location) {
                continue;
            }
            let disk = disk(s);
            let is_inside = |path: &str| {
                let folders = sources.iter().filter(|o| o.location == s.location).map(|o| &o.folder);
                let mut below = folders.filter(|f| within(path, f)).map(|f| path[f.as_str().len()..].split('/'));
                below.any(|mut names| {
                    let file = names.next_back().unwrap_or_default();
                    let is_taken = |name: &str| !name.contains('\u{FFFD}') && !s.volume.is_alias(name);
                    is_taken(file) && names.all(|name| enter(name) && is_taken(name))
                })
            };
            let all = Filter { min_size: params.min_size.max(1), enter: &|_| true, take: &|_| true };
            let wanted = |size| counts[disk].contains_key(&size);
            s.tree.files_of_size(s.tree.root(), &all, wanted, |file| {
                if !is_inside(&file.path)
                    && let Some(class) = classes.get_mut(&(disk, file.size))
                {
                    class.around.push((s.location.clone(), file.path));
                }
            });
        }
        let mut classes: Vec<Class> = classes.into_values().collect();
        classes.sort_by_cached_key(|c| {
            (Reverse(c.size.saturating_mul(c.files.len() as u64 - 1)), c.files.first().cloned())
        });
        Self(classes)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// How many files the search looks at under each folder. `None`: the folder is not known.
pub fn count_files(volume: &dyn Volume, tree: &ScanTree, folders: &[RelPath], min_size: u64) -> Vec<Option<u64>> {
    filter(volume, min_size, |f| tree.count_files(folders, f))
}
