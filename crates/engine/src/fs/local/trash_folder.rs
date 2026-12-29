//! Which trash the `trash` crate is going to use, to refuse the cases where it would copy
//! the item to another disk. The folders are those of the freedesktop.org specification.
use super::unix::cstr;
use crate::locations::mount_points;
use std::{
    env, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub fn can_trash(item: &Path) -> io::Result<bool> {
    let missing = || io::Error::from(io::ErrorKind::NotFound);
    let parent = item.parent().ok_or_else(missing)?.canonicalize()?;
    let item = parent.join(item.file_name().ok_or_else(missing)?);
    fs::symlink_metadata(&item)?;
    let mounts = mount_points();
    let disk_of = |p: &Path| {
        let holds = mounts.iter().map(|(p, _)| Path::new(p)).filter(|m| p.starts_with(m));
        holds.max_by_key(|m| m.as_os_str().len()).unwrap_or(Path::new("/"))
    };
    let disk = disk_of(&item);
    // On a server, it would be a hidden folder that nobody empties.
    let is_network = mounts.iter().any(|(p, network)| *network && disk == Path::new(p));
    if disk == item || is_network {
        return Ok(false);
    }
    let home = home_trash();
    let on_home_disk = home.as_deref().and_then(existing).is_some_and(|h| disk_of(&h) == disk);
    let trash = match home {
        Some(home) if on_home_disk => home,
        _ => disk_trash(disk),
    };
    let files = trash.join("files");
    // One disk can hold several file systems (Btrfs subvolumes): no rename between them.
    let same_file_system =
        existing(&files).and_then(|f| fs::metadata(f).ok()).is_some_and(|f| Some(f.dev()) == device(&parent));
    Ok(same_file_system
        && writable(&files)
        && writable(&trash.join("info"))
        // On the home disk, an item that cannot be moved is an error and nothing is copied.
        && (on_home_disk || movable(&parent, &item)?))
}

fn device(p: &Path) -> Option<u64> {
    fs::metadata(p).ok().map(|m| m.dev())
}

fn home_trash() -> Option<PathBuf> {
    let dir = |name| env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    dir("XDG_DATA_HOME").or_else(|| Some(dir("HOME")?.join(".local/share"))).map(|d| d.join("Trash"))
}

/// Trash of a disk mounted on `top`: the one prepared by the administrator, else our own.
fn disk_trash(top: &Path) -> PathBuf {
    // SAFETY: always succeeds.
    let uid = unsafe { libc::getuid() };
    let shared = top.join(".Trash");
    let valid = fs::symlink_metadata(&shared).is_ok_and(|m| m.is_dir() && m.mode() & libc::S_ISVTX != 0);
    let ours = shared.join(uid.to_string());
    if valid && ours.is_dir() { ours } else { top.join(format!(".Trash-{uid}")) }
}

/// The folder, or the closest one above that exists.
fn existing(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().find_map(|d| d.canonicalize().ok())
}

/// A folder where items can be added, or that can be created.
fn writable(dir: &Path) -> bool {
    match fs::metadata(dir) {
        Ok(m) => m.is_dir() && allows(dir, libc::W_OK | libc::X_OK),
        Err(e) if e.kind() == io::ErrorKind::NotFound => dir.parent().is_some_and(writable),
        Err(_) => false,
    }
}

fn allows(p: &Path, access: libc::c_int) -> bool {
    // SAFETY: a valid C string.
    cstr(p).is_ok_and(|c| unsafe { libc::access(c.as_ptr(), access) } == 0)
}

/// Whether the system lets us take the item out of its folder.
fn movable(parent: &Path, item: &Path) -> io::Result<bool> {
    let (folder, meta) = (fs::metadata(parent)?, fs::symlink_metadata(item)?);
    // SAFETY: always succeeds.
    let uid = unsafe { libc::geteuid() };
    // In a sticky folder, only the owner of an item can move it.
    let sticky = folder.mode() & libc::S_ISVTX != 0 && uid != 0 && ![folder.uid(), meta.uid()].contains(&uid);
    Ok(!sticky
        && allows(parent, libc::W_OK | libc::X_OK)
        // Its `..` entry changes.
        && (!meta.is_dir() || allows(item, libc::W_OK))
        && !protected(parent)
        && !protected(item))
}

/// `chattr +i` or `+a`, which the access rights do not show.
fn protected(p: &Path) -> bool {
    let Ok(c) = cstr(p) else { return true };
    let mut s = std::mem::MaybeUninit::<libc::statx>::zeroed();
    // SAFETY: `c` is a valid C string, and `s` is valid even if the call writes nothing.
    let s = unsafe {
        libc::statx(libc::AT_FDCWD, c.as_ptr(), libc::AT_SYMLINK_NOFOLLOW, 0, s.as_mut_ptr());
        s.assume_init()
    };
    s.stx_attributes & (libc::STATX_ATTR_IMMUTABLE | libc::STATX_ATTR_APPEND) as u64 != 0
}
