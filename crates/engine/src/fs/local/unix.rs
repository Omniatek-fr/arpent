use crate::{Error, ErrorCode, RelPath, Space};
use std::{
    ffi::CString,
    fs::{self, File, Metadata, OpenOptions},
    io,
    ops::Deref,
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
};

pub use super::trash_folder::can_trash;

pub fn cstr(p: &Path) -> io::Result<CString> {
    CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other)
}

/// The path of an item, through its folder that is kept open: what happens to the folders
/// above cannot make it lead somewhere else.
pub struct Place {
    path: PathBuf,
    _folder: Option<File>,
}

impl From<PathBuf> for Place {
    fn from(path: PathBuf) -> Self {
        Self { path, _folder: None }
    }
}

impl Deref for Place {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl Place {
    pub fn of_folder(root: &Path, dir: &RelPath) -> io::Result<Self> {
        let mut folder = open_folder(root, 0)?;
        if !dir.is_root() {
            folder = match open_beneath(&folder, dir) {
                // Before Linux 5.6, or refused by a sandbox that does not know the call.
                Err(e) if matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) => open_by_steps(folder, dir),
                r => r,
            }
            .map_err(|e| match e.raw_os_error() {
                Some(libc::ENOTDIR | libc::ELOOP) => {
                    Error::new(ErrorCode::Unsupported, "a folder of this path is a link or a file").into()
                }
                _ => e,
            })?;
        }
        Ok(Self { path: path_of(&folder), _folder: Some(folder) })
    }

    pub fn join(mut self, name: &str) -> Self {
        self.path.push(name);
        self
    }
}

/// The open folder itself, wherever it is now.
fn path_of(folder: &File) -> PathBuf {
    format!("/proc/self/fd/{}", folder.as_raw_fd()).into()
}

fn open_folder(path: &Path, flags: i32) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_DIRECTORY | flags).open(path)
}

fn open_beneath(root: &File, dir: &RelPath) -> io::Result<File> {
    let path = CString::new(dir.as_str())?;
    // SAFETY: a plain structure of integers, for which 0 means "nothing asked".
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC) as u64;
    how.resolve = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS;
    // SAFETY: `path` is a valid C string and the size is the one of `how`.
    let fd =
        unsafe { libc::syscall(libc::SYS_openat2, root.as_raw_fd(), path.as_ptr(), &raw const how, size_of_val(&how)) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: just opened, and nothing else owns it.
    Ok(unsafe { File::from_raw_fd(fd as RawFd) })
}

/// One name at a time, because O_NOFOLLOW only looks at the last one.
fn open_by_steps(root: File, dir: &RelPath) -> io::Result<File> {
    dir.components().try_fold(root, |folder, name| open_folder(&path_of(&folder).join(name), libc::O_NOFOLLOW))
}

#[allow(clippy::unnecessary_cast)]
pub fn space(p: &Path) -> io::Result<Space> {
    let c = cstr(p)?;
    let mut s = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `c` is a valid C string and `s` is written by the call when it returns 0.
    if unsafe { libc::statvfs(c.as_ptr(), s.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let s = unsafe { s.assume_init() };
    let unit = s.f_frsize as u64;
    Ok(Space { total: s.f_blocks as u64 * unit, free: s.f_bavail as u64 * unit })
}

/// `same_but_case`: the two paths only differ by the case of their letters.
pub fn rename_no_replace(from: &Path, to: &Path, same_but_case: bool) -> io::Result<()> {
    // Case change on a file system that ignores case.
    let same_file = || {
        same_but_case
            && matches!((fs::symlink_metadata(from), fs::symlink_metadata(to)),
                (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino())
    };
    #[cfg(target_os = "linux")]
    {
        let (a, b) = (cstr(from)?, cstr(to)?);
        // SAFETY: both are valid C strings.
        let r = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                libc::AT_FDCWD,
                a.as_ptr(),
                libc::AT_FDCWD,
                b.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if r == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        // Not supported by this file system (NFS, some FUSE): fall through.
        let unsupported = matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP));
        if !unsupported && !(e.kind() == io::ErrorKind::AlreadyExists && same_file()) {
            return Err(e);
        }
    }
    // A second name then the end of the first one: unlike a check then a rename, this cannot
    // replace a file created meanwhile.
    if !same_file() && fs::symlink_metadata(from)?.is_file() {
        match fs::hard_link(from, to) {
            Ok(()) => {
                return fs::remove_file(from).inspect_err(|_| {
                    let _ = fs::remove_file(to);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(e),
            // No hard links here.
            Err(_) => {}
        }
    }
    if fs::symlink_metadata(to).is_ok() && !same_file() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

pub fn open_no_follow(p: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(p)
}

pub fn open_for_times(p: &Path) -> io::Result<File> {
    open_no_follow(p)
}

pub fn is_hidden(name: &str, _: &Metadata) -> bool {
    name.starts_with('.')
}

pub fn on_disk(m: &Metadata, _: impl FnOnce() -> PathBuf) -> u64 {
    m.blocks() * 512
}

pub fn hard_link(m: &Metadata) -> Option<(u64, u64)> {
    (m.nlink() > 1).then(|| (m.dev(), m.ino()))
}

/// An NFS client believes for up to a minute what it saw in a folder, unless it is asked for the
/// date of this folder in earnest.
pub fn look_again(dir: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let path = cstr(dir)?;
        let mut answer = std::mem::MaybeUninit::<libc::statx>::uninit();
        // SAFETY: `path` is a valid C string and `answer` has the size that the call expects.
        let r = unsafe {
            libc::statx(
                libc::AT_FDCWD,
                path.as_ptr(),
                libc::AT_STATX_FORCE_SYNC,
                libc::STATX_BASIC_STATS,
                answer.as_mut_ptr(),
            )
        };
        let e = io::Error::last_os_error();
        // Before Linux 4.11, or refused by a sandbox.
        if r != 0 && !matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) {
            return Err(e);
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = dir;
    Ok(())
}

pub fn identity(p: &Path) -> io::Result<Option<u64>> {
    Ok(Some(fs::symlink_metadata(p)?.ino()))
}

pub fn trash_error(e: trash::Error) -> Error {
    match e {
        trash::Error::FileSystem { source, .. } => source.into(),
        e => Error::new(ErrorCode::Io, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_to_open_a_folder_refuse_links() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("a/b")).unwrap();
        std::os::unix::fs::symlink("a", tmp.path().join("link")).unwrap();
        let root = || open_folder(tmp.path(), 0).unwrap();
        for (path, wanted) in [("a/b", true), ("link", false), ("link/b", false), ("absent", false)] {
            let path = RelPath::parse(path).unwrap();
            assert_eq!(open_by_steps(root(), &path).is_ok(), wanted, "{path}");
            // An old kernel does not have this one.
            let r = open_beneath(&root(), &path);
            if !r.as_ref().is_err_and(|e| matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EPERM))) {
                assert_eq!(r.is_ok(), wanted, "{path}");
            }
        }
    }
}
