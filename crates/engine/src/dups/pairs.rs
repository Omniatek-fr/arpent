//! Thousands of groups, seen as a few pairs of folders that hold the same files.
use super::Group;
use crate::LocationId;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub location: LocationId,
    /// Folder; empty for the root of the location.
    pub path: String,
}

/// Two folders with files in common. `a` and `b` are the same folder for the copies that lie
/// side by side.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pair {
    pub a: Side,
    pub b: Side,
    pub files: u64,
    pub bytes: u64,
    /// (index of the group, index of the copy in `a`, index of the copy in `b`)
    #[serde(skip)]
    pub matches: Vec<(u32, u32, u32)>,
}

/// Most bytes first. The folders are the highest ones below which the paths are the same:
/// `old/pc/photos/2019/a.jpg` and `photos/2019/a.jpg` give the pair `old/pc` and the root.
pub fn pairs_of(groups: &[Group]) -> Vec<Pair> {
    let _ = groups;
    todo!()
}
