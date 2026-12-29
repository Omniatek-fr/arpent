//! A disk, or anything the system shows as a folder.
use super::{ReadStream, Volume, WriteStream};
use crate::{Entry, EntryKind, Error, ErrorCode, RelPath, Result, Space};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub struct LocalVolume {
    root: PathBuf,
}

impl LocalVolume {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn full(&self, path: &RelPath) -> PathBuf {
        let mut p = self.root.clone();
        p.extend(path.components());
        p
    }
}

impl Volume for LocalVolume {
    fn space(&self) -> Result<Space> {
        sys::space(&self.root).map_err(|e| Error::from(e).at(self.root.display()))
    }

    fn list(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        let at = |e: io::Error| Error::from(e).at(dir);
        let mut out = Vec::new();
        for item in fs::read_dir(self.full(dir)).map_err(at)? {
            let item = item.map_err(at)?;
            // Deleted since the listing started: not an error.
            let meta = match item.metadata() {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(Error::from(e).at(item.path().display())),
            };
            let os_name = item.file_name();
            out.push(entry(os_name.to_string_lossy().into_owned(), os_name.to_str().is_some(), &meta));
        }
        Ok(out)
    }

    fn stat(&self, path: &RelPath) -> Result<Entry> {
        let meta = fs::symlink_metadata(self.full(path)).map_err(|e| Error::from(e).at(path))?;
        Ok(entry(path.file_name().unwrap_or_default().to_owned(), true, &meta))
    }

    fn open_read(&self, file: &RelPath) -> Result<Box<dyn ReadStream>> {
        let full = self.full(file);
        let at = |e: io::Error| Error::from(e).at(file);
        // Opening a FIFO would block for ever.
        if !fs::symlink_metadata(&full).map_err(at)?.is_file() {
            return Err(Error::new(ErrorCode::Unsupported, "not a regular file").at(file));
        }
        Ok(Box::new(File::open(full).map_err(at)?))
    }

    fn create_new(&self, file: &RelPath) -> Result<Box<dyn WriteStream>> {
        let f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.full(file))
            .map_err(|e| Error::from(e).at(file))?;
        Ok(Box::new(LocalWriter(BufWriter::with_capacity(1 << 20, f))))
    }

    fn create_dir(&self, dir: &RelPath) -> Result<()> {
        fs::create_dir(self.full(dir)).map_err(|e| Error::from(e).at(dir))
    }

    fn rename(&self, from: &RelPath, to: &RelPath) -> Result<()> {
        sys::rename_no_replace(&self.full(from), &self.full(to)).map_err(|e| Error::from(e).at(to))
    }

    fn remove_file(&self, file: &RelPath) -> Result<()> {
        let full = self.full(file);
        let at = |e: io::Error| Error::from(e).at(file);
        // On Windows a link to a folder is removed like a folder.
        #[cfg(windows)]
        if let Ok(m) = fs::symlink_metadata(&full) {
            use std::os::windows::fs::FileTypeExt;
            if m.file_type().is_symlink_dir() {
                return fs::remove_dir(&full).map_err(at);
            }
        }
        fs::remove_file(full).map_err(at)
    }

    fn remove_dir(&self, dir: &RelPath) -> Result<()> {
        if dir.is_root() {
            return Err(Error::new(ErrorCode::Unsupported, "the root cannot be removed"));
        }
        fs::remove_dir(self.full(dir)).map_err(|e| Error::from(e).at(dir))
    }

    fn set_modified(&self, path: &RelPath, unix_ms: i64) -> Result<()> {
        let time = if unix_ms >= 0 {
            UNIX_EPOCH + Duration::from_millis(unix_ms as u64)
        } else {
            UNIX_EPOCH - Duration::from_millis(unix_ms.unsigned_abs())
        };
        sys::open_for_times(&self.full(path)).and_then(|f| f.set_modified(time)).map_err(|e| Error::from(e).at(path))
    }

    fn has_trash(&self) -> bool {
        true
    }

    fn trash(&self, path: &RelPath) -> Result<()> {
        if path.is_root() {
            return Err(Error::new(ErrorCode::Unsupported, "the root cannot be removed"));
        }
        trash::delete(self.full(path)).map_err(|e| Error::new(ErrorCode::Io, e.to_string()).at(path))
    }

    fn windows_names(&self) -> bool {
        cfg!(windows)
    }

    fn local_path(&self, path: &RelPath) -> Option<PathBuf> {
        Some(self.full(path))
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

fn entry(name: String, addressable: bool, meta: &Metadata) -> Entry {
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
        on_disk: if kind == EntryKind::File { sys::on_disk(meta).min(size) } else { 0 },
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

#[cfg(unix)]
mod sys {
    use super::*;
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

    fn cstr(p: &Path) -> io::Result<std::ffi::CString> {
        std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other)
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

    pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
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
            if !unsupported && !(e.kind() == io::ErrorKind::AlreadyExists && same_file(from, to)) {
                return Err(e);
            }
        }
        if fs::symlink_metadata(to).is_ok() && !same_file(from, to) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(from, to)
    }

    /// Case change on a file system that ignores case.
    fn same_file(a: &Path, b: &Path) -> bool {
        let differs_only_by_case = a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase();
        differs_only_by_case
            && matches!((fs::symlink_metadata(a), fs::symlink_metadata(b)),
                (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino())
    }

    pub fn open_for_times(p: &Path) -> io::Result<File> {
        File::open(p)
    }
    pub fn is_hidden(name: &str, _: &Metadata) -> bool {
        name.starts_with('.')
    }
    pub fn on_disk(m: &Metadata) -> u64 {
        m.blocks() * 512
    }
    pub fn hard_link(m: &Metadata) -> Option<(u64, u64)> {
        (m.nlink() > 1).then(|| (m.dev(), m.ino()))
    }
}

#[cfg(windows)]
mod sys {
    use super::*;
    use std::os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_HIDDEN, FILE_FLAG_BACKUP_SEMANTICS, GetDiskFreeSpaceExW, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain([0]).collect()
    }

    pub fn space(p: &Path) -> io::Result<Space> {
        let (mut free, mut total) = (0u64, 0u64);
        // SAFETY: the path is NUL-terminated and the pointers are valid for the call.
        let ok = unsafe { GetDiskFreeSpaceExW(wide(p).as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(Space { total, free }) }
    }

    pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
        // Without MOVEFILE_REPLACE_EXISTING, an existing target is an error.
        // SAFETY: both paths are NUL-terminated.
        let ok = unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), MOVEFILE_WRITE_THROUGH) };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    pub fn open_for_times(p: &Path) -> io::Result<File> {
        const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
        OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(p)
    }
    pub fn is_hidden(_: &str, m: &Metadata) -> bool {
        m.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
    }
    pub fn on_disk(m: &Metadata) -> u64 {
        m.len()
    }
    pub fn hard_link(_: &Metadata) -> Option<(u64, u64)> {
        None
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
}
