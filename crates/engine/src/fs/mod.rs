//! The storage abstraction and its implementations.
use crate::{Entry, Error, ErrorCode, RelPath, Result, Space};
use std::io::{Read, Seek, Write};

pub mod local;
pub mod smb;

/// After such an error, the operation may still take place later on the server.
pub fn is_unconfirmed(e: &Error) -> bool {
    e.code == ErrorCode::Unreachable || e.detail == smb::UNCONFIRMED
}

pub trait ReadStream: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadStream for T {}

/// A file being written. Dropping it without [`WriteStream::finish`] leaves an incomplete
/// file behind: the caller removes it.
pub trait WriteStream: Write + Seek + Send {
    /// Flushes everything to the storage and closes. Write errors that were delayed are
    /// reported here, so data is only safe once this returned `Ok`.
    fn finish(self: Box<Self>) -> Result<()>;
}

/// A disk or a share. All calls block; implementations are used from several threads.
///
/// Symbolic links are never followed: `stat` and `list` describe the link itself, and
/// `remove_file` removes the link.
pub trait Volume: Send + Sync {
    fn space(&self) -> Result<Space>;
    /// Entries of a folder, without `.` and `..`, in any order.
    fn list(&self, dir: &RelPath) -> Result<Vec<Entry>>;
    /// Same as `list`, for an operation that will delete, move or archive what it finds.
    ///
    /// Some servers follow the links themselves and show them as ordinary folders: emptying
    /// such a folder would empty its target, somewhere else. If `dir` is one of those, this
    /// fails with `Unsupported`.
    fn list_own(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        self.list(dir)
    }
    /// For an operation that will delete, move or archive something in `dir`, once for each
    /// `dir` and before any call of `list_own`. Fails with `Unsupported` if `dir` or a folder
    /// above it is certainly a link followed by the server: what it shows is somewhere else.
    fn check_own_ancestors(&self, _dir: &RelPath) -> Result<()> {
        Ok(())
    }
    /// Whether a listed name is, or may be, a short alias that the server made up because
    /// Windows does not accept the real name. It is enough to delete, or to rename inside the
    /// volume; a copy or an archive would lose the real name.
    fn is_alias(&self, _name: &str) -> bool {
        false
    }
    fn stat(&self, path: &RelPath) -> Result<Entry>;
    /// The number of a file on its disk. Two files of one disk with different numbers are two
    /// files. With equal numbers, even through two volumes, they may be one file with two names,
    /// or seen by two ways. `None`: nothing is known.
    fn identity(&self, _file: &RelPath) -> Result<Option<u64>> {
        Ok(None)
    }
    /// Forgets what this computer remembers of a folder, if it does. A mounted share can show for
    /// a while a file that another way to the same folder has just taken away.
    fn look_again(&self, _dir: &RelPath) -> Result<()> {
        Ok(())
    }
    fn open_read(&self, file: &RelPath) -> Result<Box<dyn ReadStream>>;
    /// Creates a file. Fails with `AlreadyExists` if the name is taken: replacing is
    /// always an explicit decision taken above.
    fn create_new(&self, file: &RelPath) -> Result<Box<dyn WriteStream>>;
    /// Fails with `AlreadyExists` if the name is taken. The parent must exist.
    fn create_dir(&self, dir: &RelPath) -> Result<()>;
    /// Renames or moves inside the volume. Never replaces: `AlreadyExists`. Changing only
    /// the case of a name is allowed.
    fn rename(&self, from: &RelPath, to: &RelPath) -> Result<()>;
    fn remove_file(&self, file: &RelPath) -> Result<()>;
    /// Removes an empty folder: `NotEmpty` otherwise.
    fn remove_dir(&self, dir: &RelPath) -> Result<()>;
    fn set_modified(&self, path: &RelPath, unix_ms: i64) -> Result<()>;
    /// Whether [`Volume::trash`] works here.
    fn has_trash(&self) -> bool {
        false
    }
    /// Whether this item can go to the trash without being copied to another disk. A disk can
    /// have a trash and refuse it for some items.
    fn can_trash(&self, _path: &RelPath) -> bool {
        self.has_trash()
    }
    /// Sends a file or a folder to the system trash.
    fn trash(&self, _path: &RelPath) -> Result<()> {
        Err(Error::new(ErrorCode::NoTrash, "no trash on this storage"))
    }
    /// Whether new names must follow the Windows rules (see [`crate::path::check_new_name`]).
    fn windows_names(&self) -> bool;
    /// The path in the local file system, if there is one.
    fn local_path(&self, _path: &RelPath) -> Option<std::path::PathBuf> {
        None
    }
}
