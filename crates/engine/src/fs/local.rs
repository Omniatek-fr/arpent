//! A disk, or anything the system shows as a folder.
use super::{ReadStream, Volume, WriteStream};
use crate::{Entry, EntryKind, Error, ErrorCode, RelPath, Result, Space};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[cfg(unix)]
mod trash_folder;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as sys;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

pub struct LocalVolume {
    root: PathBuf,
    trash: bool,
}

impl LocalVolume {
    /// The root can itself be a link: it is what the user picked.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), trash: true }
    }

    pub fn with_trash(self, trash: bool) -> Self {
        Self { trash, ..self }
    }

    /// The path as the system shows it. It follows the links met on the way.
    fn full(&self, path: &RelPath) -> Result<PathBuf> {
        let mut p = self.root.clone();
        for name in path.components() {
            if cfg!(windows) && altered_by_win32(name) {
                return Err(Error::new(ErrorCode::InvalidName, format!("{name:?} cannot be reached")).at(path));
            }
            p.push(name);
        }
        Ok(p)
    }

    /// Where to act on an item, once sure that no folder between the root and it is a link.
    /// The item itself can be one. Someone else can replace a folder by a link after it was
    /// listed: following it would read or delete files somewhere else.
    fn place(&self, path: &RelPath) -> Result<sys::Place> {
        let full = self.full(path)?;
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return Ok(sys::Place::from(full));
        };
        sys::Place::of_folder(&self.root, &folder).map(|p| p.join(name)).map_err(|e| Error::from(e).at(path))
    }

    fn read(&self, dir: &RelPath, path: &Path) -> Result<Vec<Entry>> {
        let at = |e: io::Error| Error::from(e).at(dir);
        let mut out = Vec::new();
        for item in fs::read_dir(path).map_err(at)? {
            let item = item.map_err(at)?;
            let os_name = item.file_name();
            // Deleted since the listing started: not an error.
            let meta = match item.metadata() {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(Error::from(e).at(self.root.join(dir.as_str()).join(os_name).display())),
            };
            let addressable = os_name.to_str().is_some_and(|n| !(cfg!(windows) && altered_by_win32(n)));
            out.push(entry(os_name.to_string_lossy().into_owned(), addressable, &meta, || item.path()));
        }
        Ok(out)
    }
}

/// Whether Win32 takes this name for another one. It removes a final dot or space, and reads
/// the other characters as a path. Such names come from other systems (Linux, WSL, macOS).
fn altered_by_win32(name: &str) -> bool {
    name.contains(['\\', '/', ':']) || name.ends_with(['.', ' '])
}

impl Volume for LocalVolume {
    fn space(&self) -> Result<Space> {
        sys::space(&self.root).map_err(|e| Error::from(e).at(self.root.display()))
    }

    fn list(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        self.read(dir, &self.full(dir)?)
    }

    fn list_own(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        self.full(dir)?;
        let place = sys::Place::of_folder(&self.root, dir).map_err(|e| Error::from(e).at(dir))?;
        self.read(dir, &place)
    }

    fn stat(&self, path: &RelPath) -> Result<Entry> {
        let full = self.full(path)?;
        let meta = fs::symlink_metadata(&full).map_err(|e| Error::from(e).at(path))?;
        Ok(entry(path.file_name().unwrap_or_default().to_owned(), true, &meta, || full))
    }

    fn look_again(&self, dir: &RelPath) -> Result<()> {
        sys::look_again(&self.full(dir)?).map_err(|e| Error::from(e).at(dir))
    }

    fn identity(&self, file: &RelPath) -> Result<Option<u64>> {
        sys::identity(&self.place(file)?).map_err(|e| Error::from(e).at(file))
    }

    fn open_read(&self, file: &RelPath) -> Result<Box<dyn ReadStream>> {
        let place = self.place(file)?;
        let at = |e: io::Error| Error::from(e).at(file);
        // Opening a FIFO would block for ever.
        if !fs::symlink_metadata(&*place).map_err(at)?.is_file() {
            return Err(Error::new(ErrorCode::Unsupported, "not a regular file").at(file));
        }
        Ok(Box::new(sys::open_no_follow(&place).map_err(at)?))
    }

    fn create_new(&self, file: &RelPath) -> Result<Box<dyn WriteStream>> {
        let f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&*self.place(file)?)
            .map_err(|e| Error::from(e).at(file))?;
        Ok(Box::new(LocalWriter(BufWriter::with_capacity(1 << 20, f))))
    }

    fn create_dir(&self, dir: &RelPath) -> Result<()> {
        fs::create_dir(&*self.place(dir)?).map_err(|e| Error::from(e).at(dir))
    }

    fn rename(&self, from: &RelPath, to: &RelPath) -> Result<()> {
        let same_but_case = from.as_str().to_lowercase() == to.as_str().to_lowercase();
        sys::rename_no_replace(&self.place(from)?, &self.place(to)?, same_but_case).map_err(|e| Error::from(e).at(to))
    }

    fn remove_file(&self, file: &RelPath) -> Result<()> {
        let place = self.place(file)?;
        let at = |e: io::Error| Error::from(e).at(file);
        // On Windows a link to a folder is removed like a folder.
        #[cfg(windows)]
        if let Ok(m) = fs::symlink_metadata(&*place) {
            use std::os::windows::fs::FileTypeExt;
            if m.file_type().is_symlink_dir() {
                return fs::remove_dir(&*place).map_err(at);
            }
        }
        fs::remove_file(&*place).map_err(at)
    }

    fn remove_dir(&self, dir: &RelPath) -> Result<()> {
        if dir.is_root() {
            return Err(Error::new(ErrorCode::Unsupported, "the root cannot be removed"));
        }
        fs::remove_dir(&*self.place(dir)?).map_err(|e| Error::from(e).at(dir))
    }

    fn set_modified(&self, path: &RelPath, unix_ms: i64) -> Result<()> {
        let time = if unix_ms >= 0 {
            UNIX_EPOCH + Duration::from_millis(unix_ms as u64)
        } else {
            UNIX_EPOCH - Duration::from_millis(unix_ms.unsigned_abs())
        };
        sys::open_for_times(&self.place(path)?).and_then(|f| f.set_modified(time)).map_err(|e| Error::from(e).at(path))
    }

    fn has_trash(&self) -> bool {
        self.trash
    }

    fn can_trash(&self, path: &RelPath) -> bool {
        self.trash && !path.is_root() && self.place(path).is_ok_and(|p| sys::can_trash(&p).unwrap_or(false))
    }

    /// `Unsupported` if the trash does not take this item: only a permanent deletion can.
    fn trash(&self, path: &RelPath) -> Result<()> {
        let refused = |detail: &str| Err(Error::new(ErrorCode::NoTrash, detail).at(path));
        if path.is_root() {
            return refused("the root cannot be removed");
        }
        if !self.trash {
            return refused("no trash on this storage");
        }
        let place = self.place(path)?;
        // Else the `trash` crate would copy the item to the trash of the system disk, then
        // delete it, without progress and without a way to stop.
        if !sys::can_trash(&place).map_err(|e| Error::from(e).at(path))? {
            return refused("no trash on this disk for this item");
        }
        trash::delete(&*place).map_err(|e| sys::trash_error(e).at(path))
    }

    fn windows_names(&self) -> bool {
        cfg!(windows)
    }

    fn local_path(&self, path: &RelPath) -> Option<PathBuf> {
        self.full(path).ok()
    }
}

struct LocalWriter(BufWriter<File>);

impl Write for LocalWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl io::Seek for LocalWriter {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        self.0.seek(pos)
    }
}
impl WriteStream for LocalWriter {
    fn finish(self: Box<Self>) -> Result<()> {
        let f = self.0.into_inner().map_err(|e| e.into_error())?;
        // A copy may be followed by the deletion of the source: the data must be on disk.
        f.sync_all()?;
        Ok(())
    }
}

fn entry(name: String, addressable: bool, meta: &Metadata, path: impl FnOnce() -> PathBuf) -> Entry {
    let t = meta.file_type();
    let kind = if t.is_symlink() {
        EntryKind::Symlink
    } else if t.is_dir() {
        EntryKind::Dir
    } else if t.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    };
    let size = if kind == EntryKind::File { meta.len() } else { 0 };
    Entry {
        hidden: sys::is_hidden(&name, meta),
        name,
        kind,
        size,
        on_disk: if kind == EntryKind::File { sys::on_disk(meta, path).min(size) } else { 0 },
        modified: meta.modified().ok().map(unix_ms),
        addressable,
        hard_link: if kind == EntryKind::File { sys::hard_link(meta) } else { None },
    }
}

fn unix_ms(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn p(s: &str) -> RelPath {
        RelPath::parse(s).unwrap()
    }

    #[test]
    fn never_replaces_and_round_trips() {
        let tmp = tempfile::tempdir().unwrap();
        let v = LocalVolume::new(tmp.path());
        for (name, text) in [("a.txt", "un"), ("b.txt", "deux")] {
            let mut w = v.create_new(&p(name)).unwrap();
            w.write_all(text.as_bytes()).unwrap();
            w.finish().unwrap();
        }
        assert_eq!(v.create_new(&p("a.txt")).err().unwrap().code, ErrorCode::AlreadyExists);
        assert_eq!(v.rename(&p("a.txt"), &p("b.txt")).unwrap_err().code, ErrorCode::AlreadyExists);
        v.rename(&p("a.txt"), &p("A.txt")).unwrap();
        v.set_modified(&p("b.txt"), 1_000_000_000_000).unwrap();
        let e = v.stat(&p("b.txt")).unwrap();
        assert_eq!((e.size, e.modified), (4, Some(1_000_000_000_000)));
        let mut s = String::new();
        v.open_read(&p("b.txt")).unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s, "deux");
        assert!(v.space().unwrap().total > 0);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_described_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("cible")).unwrap();
        fs::write(tmp.path().join("cible/garder.txt"), "x").unwrap();
        std::os::unix::fs::symlink("cible", tmp.path().join("lien")).unwrap();
        let v = LocalVolume::new(tmp.path());
        assert_eq!(v.stat(&p("lien")).unwrap().kind, EntryKind::Symlink);
        v.remove_file(&p("lien")).unwrap();
        assert!(tmp.path().join("cible/garder.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_replaced_by_a_link_is_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let (shared, other) = (tmp.path().join("shared"), tmp.path().join("other"));
        fs::create_dir_all(other.join("deep")).unwrap();
        fs::write(other.join("deep/keep.txt"), "x").unwrap();
        fs::create_dir(&shared).unwrap();
        std::os::unix::fs::symlink(&other, shared.join("sub")).unwrap();
        std::os::unix::fs::symlink(&shared, tmp.path().join("root")).unwrap();
        fs::write(shared.join("mine.txt"), "x").unwrap();
        // The root itself can be a link.
        let v = LocalVolume::new(tmp.path().join("root"));
        let refused = |r: Result<()>| assert_eq!(r.unwrap_err().code, ErrorCode::Unsupported);
        refused(v.list_own(&p("sub")).map(drop));
        refused(v.list_own(&p("sub/deep")).map(drop));
        refused(v.open_read(&p("sub/deep/keep.txt")).map(drop));
        refused(v.create_new(&p("sub/new.txt")).map(drop));
        refused(v.rename(&p("sub/deep"), &p("stolen")));
        refused(v.remove_file(&p("sub/deep/keep.txt")));
        refused(v.trash(&p("sub/deep")));
        assert!(other.join("deep/keep.txt").exists());

        let names: Vec<_> = v.list_own(&p("")).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        v.create_dir(&p("dir")).unwrap();
        v.rename(&p("mine.txt"), &p("dir/mine.txt")).unwrap();
        assert_eq!(v.list_own(&p("dir")).unwrap().len(), 1);
        v.remove_file(&p("dir/mine.txt")).unwrap();
        v.remove_dir(&p("dir")).unwrap();
    }

    /// The home trash and `/dev/shm` are on two disks.
    #[cfg(target_os = "linux")]
    #[test]
    fn trash_never_copies_to_another_disk() {
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: always succeeds.
        let Ok(tmp) = tempfile::tempdir_in("/dev/shm") else { return };
        if unsafe { libc::getuid() } == 0 {
            return;
        }
        let v = LocalVolume::new("/dev/shm");
        let locked = p(tmp.path().file_name().unwrap().to_str().unwrap());
        let item = locked.join("item").unwrap();
        fs::create_dir(tmp.path().join("item")).unwrap();
        fs::write(tmp.path().join("item/a.txt"), "x").unwrap();
        assert!(v.can_trash(&item));
        assert!(!v.with_trash(false).can_trash(&item));

        // The trash of the disk can be created, but the item cannot be taken out of its folder.
        let v = LocalVolume::new("/dev/shm");
        let rights = |mode| fs::set_permissions(tmp.path(), fs::Permissions::from_mode(mode)).unwrap();
        rights(0o500);
        let result = (v.can_trash(&item), v.trash(&item).unwrap_err().code);
        rights(0o700);
        assert_eq!(result, (false, ErrorCode::NoTrash));
        assert!(tmp.path().join("item/a.txt").exists());

        // /proc never takes a trash folder.
        assert!(!LocalVolume::new("/proc").can_trash(&p("self")));
    }

    #[test]
    fn names_that_win32_would_change() {
        for bad in ["notes.txt.", "notes ", r"C:\Users", "a:b"] {
            assert!(altered_by_win32(bad), "{bad}");
        }
        for good in ["aux.h", ".profile", "a b", "\u{65e5}\u{672c}"] {
            assert!(!altered_by_win32(good), "{good}");
        }
    }
}
