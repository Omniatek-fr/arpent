//! Data shared with the interface. Field names are camelCase in JSON.
use crate::{Error, RelPath};
use serde::{Deserialize, Serialize};

/// `local:<mount point>` or `smb:<host>[:port]/<share>`. Opaque for the interface.
pub type LocationId = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Space {
    pub total: u64,
    /// Available to the user, which can be less than what is free on the disk.
    pub free: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LocationKind {
    Fixed,
    Removable,
    /// A network file system mounted by the system (NFS, CIFS, mapped drive).
    NetworkMount,
    Smb,
}

/// Something with a capacity that can be opened: a disk or a share.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub id: LocationId,
    pub kind: LocationKind,
    pub label: String,
    /// Mount point, or `\\server\share`.
    pub address: String,
    pub fs_type: Option<String>,
    /// `None` when it could not be read (server off, access refused).
    pub space: Option<Space>,
    /// Locations with the same value share the same disk: count its space once.
    pub space_group: Option<String>,
    pub read_only: bool,
    /// Deleted items can go to the system trash. False for a share, a network mount and, on
    /// Windows, a removable disk.
    pub trash: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    File,
    Dir,
    /// Never followed.
    Symlink,
    /// Socket, device, FIFO.
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
    /// Bytes. 0 for a folder.
    pub size: u64,
    /// Space really used if the storage tells (sparse files), otherwise `size`.
    pub on_disk: u64,
    /// Milliseconds since 1970-01-01 UTC.
    pub modified: Option<i64>,
    pub hidden: bool,
    /// False when the real name is not valid Unicode: shown and counted, but no
    /// operation is possible on it.
    pub addressable: bool,
    /// Identity of a file with several names on the same volume, to count it once.
    #[serde(skip)]
    pub hard_link: Option<(u64, u64)>,
}

/// What an operation could not handle.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub path: String,
    pub reason: Error,
}

/// A path on a location, as the interface sends it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub location: LocationId,
    pub path: RelPath,
}
