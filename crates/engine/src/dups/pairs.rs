//! Thousands of groups, seen as a few pairs of folders that hold the same files.
use super::Group;
use crate::LocationId;
use serde::Serialize;
use std::collections::{HashMap, hash_map::Entry};

/// A file with more copies than this has no pair: it would have too many, and says little
/// about the folders. It is still in the list of files.
const MAX_COPIES: usize = 8;
/// Far more than anybody reads. Once there are so many, only those already seen grow.
const MAX_PAIRS: usize = 100_000;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub location: LocationId,
    /// Folder; empty for the root of the location.
    pub path: String,
}

/// Two folders with files in common. `a` and `b` are the same folder for the copies that lie
/// side by side: `b` then has the copy with the longest name.
#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    /// Stays the same when more files are found.
    pub key: (Side, Side),
    pub a: Side,
    pub b: Side,
    /// Files in common. In a single folder, every copy that would go.
    pub files: u64,
    pub bytes: u64,
    /// (index of the group, index of the copy in `a`, index of the copy in `b`)
    pub matches: Vec<(u32, u32, u32)>,
}

pub fn has_pairs(group: &Group) -> bool {
    group.copies.len() <= MAX_COPIES
}

/// Most bytes first. Below the two folders the paths are the same: `old/pc/photos/2019/a.jpg`
/// and `backup/photos/2019/a.jpg` give `old/pc/photos` and `backup/photos` if all the files in
/// common are in `photos`, else `old/pc` and `backup`.
pub fn pairs_of(groups: &[Group]) -> Vec<Pair> {
    struct Building<'a> {
        matches: Vec<(u32, u32, u32)>,
        /// Folders that all the matches share, below both sides.
        shared: Vec<&'a str>,
    }
    type Key<'a> = (&'a str, &'a str);
    let mut found: HashMap<(Key, Key), Building> = HashMap::new();
    for (g, group) in groups.iter().enumerate().filter(|(_, g)| has_pairs(g)) {
        for i in 0..group.copies.len() {
            for j in i + 1..group.copies.len() {
                let (one, two) = (&group.copies[i], &group.copies[j]);
                let (top_one, top_two, below) = split(&one.path, &two.path);
                let (one, two) = ((one.location.as_str(), top_one), (two.location.as_str(), top_two));
                // Side by side: all are compared to the first one of the folder, which would stay.
                let is_beside = |k: usize| {
                    let c = &group.copies[k];
                    c.location == group.copies[i].location && folder_of(&c.path) == top_one
                };
                if one == two && (0..i).any(is_beside) {
                    continue;
                }
                let (key, indexes) = if one <= two { ((one, two), (i, j)) } else { ((two, one), (j, i)) };
                let folders: Vec<&str> = below.split('/').collect();
                let folders = &folders[..folders.len() - 1];
                if found.len() >= MAX_PAIRS && !found.contains_key(&key) {
                    continue;
                }
                let pair =
                    found.entry(key).or_insert_with(|| Building { matches: Vec::new(), shared: folders.to_vec() });
                let same = pair.shared.iter().zip(folders).take_while(|(a, b)| a == b).count();
                pair.shared.truncate(same);
                pair.matches.push((g as u32, indexes.0 as u32, indexes.1 as u32));
            }
        }
    }
    let side = |(location, path): Key, shared: &[&str]| {
        let names = Some(path).filter(|p| !p.is_empty()).into_iter().chain(shared.iter().copied());
        Side { location: location.to_owned(), path: names.collect::<Vec<_>>().join("/") }
    };
    let mut found: Vec<Pair> = found
        .into_iter()
        .map(|((a, b), p)| Pair {
            key: (side(a, &[]), side(b, &[])),
            a: side(a, &p.shared),
            b: side(b, &p.shared),
            files: 0,
            bytes: 0,
            matches: p.matches,
        })
        .collect();
    // Files with the same name and files that were renamed can lead to the same two folders, in
    // one order or the other.
    found.sort_by(|x, y| x.key.cmp(&y.key));
    let mut known: HashMap<(Side, Side), usize> = HashMap::new();
    let mut pairs: Vec<Pair> = Vec::new();
    for pair in found {
        let sides = if pair.a <= pair.b { (&pair.a, &pair.b) } else { (&pair.b, &pair.a) };
        match known.entry((sides.0.clone(), sides.1.clone())) {
            Entry::Vacant(e) => {
                e.insert(pairs.len());
                pairs.push(pair);
            }
            Entry::Occupied(e) => {
                let into = &mut pairs[*e.get()];
                let is_swapped = into.a != pair.a;
                let turn = |(g, a, b)| if is_swapped { (g, b, a) } else { (g, a, b) };
                into.matches.extend(pair.matches.into_iter().map(turn));
                into.matches.sort_unstable();
            }
        }
    }
    for pair in &mut pairs {
        let mut last = None;
        for &(g, ..) in &pair.matches {
            if pair.a == pair.b || last != Some(g) {
                pair.files += 1;
                pair.bytes = pair.bytes.saturating_add(groups[g as usize].size);
            }
            last = Some(g);
        }
    }
    pairs.sort_by(|x, y| y.bytes.cmp(&x.bytes).then_with(|| x.key.cmp(&y.key)));
    pairs
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The folders above what the two paths have in common at their end, and that common part. It
/// has at least the name of the file if it is the same, else `below` is empty and the folders
/// are those of the files.
fn split<'a>(a: &'a str, b: &'a str) -> (&'a str, &'a str, &'a str) {
    let mut common = 0;
    for (x, y) in a.rsplit('/').zip(b.rsplit('/')) {
        if x != y {
            break;
        }
        common += x.len() + 1;
    }
    let top = |p: &'a str| p.get(..p.len().saturating_sub(common)).unwrap_or_default();
    if common == 0 {
        return (folder_of(a), folder_of(b), "");
    }
    (top(a), top(b), &a[(a.len() + 1).saturating_sub(common)..])
}
