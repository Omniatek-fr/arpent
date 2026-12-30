//! What the scans already tell: only files of the same size can be the same.
use super::ASIDE_FOLDER;
use crate::{
    LocationId, RelPath, Volume,
    scan::{Filter, ScanTree},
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

fn filter<T>(volume: &dyn Volume, min_size: u64, ask: impl FnOnce(&Filter) -> T) -> T {
    let take = |name: &str| !name.contains('\u{FFFD}') && !volume.is_alias(name);
    let enter = |name: &str| enter(name) && !volume.is_alias(name);
    // Empty files are all the same, and free nothing.
    ask(&Filter { min_size: min_size.max(1), enter: &enter, take: &take })
}

impl Candidates {
    /// Those with the most to gain first.
    pub fn new(sources: &[Source], params: Params) -> Self {
        // A folder inside another one would show its files twice.
        let is_repeated = |i: usize| {
            let s = &sources[i];
            sources.iter().enumerate().any(|(j, other)| {
                let inside = other.location == s.location && s.folder.is_within(&other.folder);
                j != i && inside && (s.folder != other.folder || j < i)
            })
        };
        let sources: Vec<&Source> = (0..sources.len()).filter(|&i| !is_repeated(i)).map(|i| &sources[i]).collect();
        let disk = |s: &'_ Source| if params.across { String::new() } else { s.disk.clone() };

        let mut counts: HashMap<(String, u64), u32> = HashMap::new();
        for s in &sources {
            let mut here: HashMap<u64, u32> = HashMap::new();
            filter(s.volume, params.min_size, |f| {
                s.tree.file_sizes(&s.folder, f, |size| *here.entry(size).or_default() += 1)
            });
            for (size, count) in here {
                *counts.entry((disk(s), size)).or_default() += count;
            }
        }
        counts.retain(|_, count| *count > 1);

        let mut classes: HashMap<(String, u64), Vec<(LocationId, String)>> = HashMap::new();
        for s in &sources {
            let disk = disk(s);
            let wanted = |size| counts.contains_key(&(disk.clone(), size));
            filter(s.volume, params.min_size, |f| {
                s.tree.files_of_size(&s.folder, f, wanted, |file| {
                    classes.entry((disk.clone(), file.size)).or_default().push((s.location.clone(), file.path));
                })
            });
        }
        let mut classes: Vec<Class> = classes.into_iter().map(|((_, size), files)| Class { size, files }).collect();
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
