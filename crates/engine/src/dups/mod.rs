//! Files that are present several times: finding them, setting copies aside, putting them
//! back, deleting them for good.
//!
//! Two rules hold everywhere: at least one copy stays in place, and one file seen by two ways
//! (a link, two shares of one folder) is never taken for two copies.
use crate::LocationId;
use serde::{Deserialize, Serialize};

mod aside;
mod cache;
mod candidates;
mod journal;
mod pairs;
mod search;
#[cfg(test)]
mod tests;

pub use aside::{Move, Open, Outcome, SetAside};
pub use cache::HashCache;
pub use candidates::{Candidates, Params, Source, count_files, is_searched};
pub use journal::Batch;
pub use pairs::{Pair, Side, has_pairs, pairs_of};
pub use search::{Found, Place, search};

/// Name of the folder that receives what is set aside. Never searched.
pub const ASIDE_FOLDER: &str = "Arpent-duplicates";

/// A copy, as the search saw it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileCopy {
    pub location: LocationId,
    pub path: String,
    pub modified: Option<i64>,
}

/// Files with the same content, at least two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub size: u64,
    /// The one with the shortest path first: it is the most likely original.
    pub copies: Vec<FileCopy>,
}

impl Group {
    /// What would be free if a single copy was left.
    pub fn excess(&self) -> u64 {
        self.size.saturating_mul(self.copies.len().saturating_sub(1) as u64)
    }
}

/// Whether a file seems to belong to a program or to the system, which may need every copy.
pub fn looks_like_program(path: &str) -> bool {
    const ANYWHERE: [&str; 11] = [
        "Program Files",
        "Program Files (x86)",
        "ProgramData",
        "AppData",
        "WindowsApps",
        "steamapps",
        "node_modules",
        "site-packages",
        ".git",
        ".venv",
        "flatpak",
    ];
    const AT_THE_TOP: [&str; 8] = ["Windows", "usr", "lib", "opt", "var", "etc", "boot", "snap"];
    let is = |list: &[&str], name: &str| list.iter().any(|known| known.eq_ignore_ascii_case(name));
    let mut names = path.split('/');
    let first = names.next().unwrap_or_default();
    is(&AT_THE_TOP, first) || is(&ANYWHERE, first) || names.any(|name| is(&ANYWHERE, name))
}

/// Name of a folder for what is set aside now, in the time of this computer.
pub fn stamp(at: i64) -> String {
    let time =
        jiff::Timestamp::from_millisecond(at).unwrap_or_default().to_zoned_datetime(jiff::tz::TimeZone::system());
    time.strftime("%Y-%m-%d-%H%M%S").to_string()
}
