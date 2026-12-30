//! Files that are present several times: finding them, setting copies aside, putting them
//! back, deleting them for good.
//!
//! Two rules hold everywhere: at least one copy stays in place, and one file seen by two ways
//! (a link, two shares of one folder) is never taken for two copies.
mod aside;
mod cache;
mod pairs;
mod search;

pub use aside::{Batch, Move, SetAside, SetAsideReport};
pub use cache::HashCache;
pub use pairs::{Pair, Side, pairs_of};
pub use search::{Found, Params, Place, search};

use crate::LocationId;
use serde::Serialize;

/// Name of the folder that receives what is set aside. Never searched, never scanned for
/// duplicates.
pub const ASIDE_FOLDER: &str = "Arpent-duplicates";

/// A copy, as the search saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Copy {
    pub location: LocationId,
    pub path: String,
    pub modified: Option<i64>,
}

/// Files with the same content, at least two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub size: u64,
    #[serde(skip)]
    pub hash: [u8; 32],
    pub copies: Vec<Copy>,
}

impl Group {
    /// What would be free if a single copy was left.
    pub fn excess(&self) -> u64 {
        self.size.saturating_mul(self.copies.len().saturating_sub(1) as u64)
    }
}
