use super::*;
use crate::{ReadStream, Space, WriteStream};
use std::{
    fs,
    io::{self, Seek, SeekFrom, Write},
    path::Path,
};

fn p(s: &str) -> RelPath {
    RelPath::parse(s).unwrap()
}

fn read(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).unwrap()
}

/// Names under a folder, to prove that no temporary file is left.
fn names(dir: impl AsRef<Path>) -> Vec<String> {
    let mut v: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    v.sort();
    v
}

/// A local volume on which some calls fail.
#[derive(Default)]
struct Faulty {
    inner: Option<LocalVolume>,
    /// Files whose name contains this cannot be read.
    unreadable: Option<&'static str>,
    /// Writing fails with this error after the first block.
    write_error: Option<io::ErrorKind>,
    /// Renaming to a name that ends with this fails.
    no_rename_to: Option<&'static str>,
    /// Renaming to a name that ends with this works, but the answer is lost.
    lost_answer: Option<&'static str>,
}

impl Faulty {
    fn on(root: &Path) -> Self {
        Self { inner: Some(LocalVolume::new(root)), ..Default::default() }
    }
    fn v(&self) -> &LocalVolume {
        self.inner.as_ref().unwrap()
    }
}

struct FaultyWriter(Box<dyn WriteStream>, io::ErrorKind, usize);
impl Write for FaultyWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.2 += 1;
        if self.2 > 1 { Err(self.1.into()) } else { self.0.write(&buf[..buf.len().min(3)]) }
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl Seek for FaultyWriter {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.seek(pos)
    }
}
impl WriteStream for FaultyWriter {
    fn finish(self: Box<Self>) -> Result<()> {
        self.0.finish()
    }
}

impl Volume for Faulty {
    fn space(&self) -> Result<Space> {
        self.v().space()
    }
    fn list(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        self.v().list(dir)
    }
    fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.v().stat(path)
    }
    fn open_read(&self, file: &RelPath) -> Result<Box<dyn ReadStream>> {
        if self.unreadable.is_some_and(|n| file.as_str().contains(n)) {
            return Err(Error::new(ErrorCode::AccessDenied, "test"));
        }
        self.v().open_read(file)
    }
    fn create_new(&self, file: &RelPath) -> Result<Box<dyn WriteStream>> {
        let w = self.v().create_new(file)?;
        Ok(match self.write_error {
            Some(kind) => Box::new(FaultyWriter(w, kind, 0)),
            None => w,
        })
    }
    fn create_dir(&self, dir: &RelPath) -> Result<()> {
        self.v().create_dir(dir)
    }
    fn rename(&self, from: &RelPath, to: &RelPath) -> Result<()> {
        if self.no_rename_to.is_some_and(|n| to.as_str().ends_with(n) && from.as_str().ends_with(".part")) {
            return Err(Error::new(ErrorCode::AccessDenied, "test"));
        }
        self.v().rename(from, to)?;
        if self.lost_answer.is_some_and(|n| to.as_str().ends_with(n)) {
            return Err(Error::new(ErrorCode::Unreachable, "test"));
        }
        Ok(())
    }
    fn remove_file(&self, file: &RelPath) -> Result<()> {
        self.v().remove_file(file)
    }
    fn remove_dir(&self, dir: &RelPath) -> Result<()> {
        self.v().remove_dir(dir)
    }
    fn set_modified(&self, path: &RelPath, unix_ms: i64) -> Result<()> {
        self.v().set_modified(path, unix_ms)
    }
    fn windows_names(&self) -> bool {
        false
    }
}

fn two_folders() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    (tmp, a, b)
}

#[test]
fn a_failed_replace_keeps_the_old_file() {
    let (_tmp, a, b) = two_folders();
    fs::write(a.join("f.txt"), "new content").unwrap();
    fs::write(b.join("f.txt"), "old").unwrap();
    let src = LocalVolume::new(&a);

    let full = Faulty { write_error: Some(io::ErrorKind::StorageFull), ..Faulty::on(&b) };
    let e = copy(&src, &[p("f.txt")], &full, &p(""), Conflict::Replace, false, &Task::new()).unwrap_err();
    assert_eq!(e.code, ErrorCode::NoSpace);
    assert_eq!((read(b.join("f.txt")).as_str(), names(&b)), ("old", vec!["f.txt".to_owned()]));

    // The other weak point: the old file is aside and the new one cannot take its name.
    let stuck = Faulty { no_rename_to: Some("f.txt"), ..Faulty::on(&b) };
    let r = move_(&src, &[p("f.txt")], &stuck, &p(""), Conflict::Replace, false, &Task::new()).unwrap();
    assert_eq!(r.skipped.len(), 1);
    assert_eq!((read(b.join("f.txt")).as_str(), names(&b)), ("old", vec!["f.txt".to_owned()]));
    assert_eq!(read(a.join("f.txt")), "new content");

    let cut = Faulty { lost_answer: Some(".old"), ..Faulty::on(&b) };
    let e = copy(&src, &[p("f.txt")], &cut, &p(""), Conflict::Replace, false, &Task::new()).unwrap_err();
    assert_eq!((e.code, e.detail.as_str()), (ErrorCode::Unreachable, "test"));
    assert_eq!((read(b.join("f.txt")).as_str(), names(&b)), ("old", vec!["f.txt".to_owned()]));

    copy(&src, &[p("f.txt")], &LocalVolume::new(&b), &p(""), Conflict::Replace, false, &Task::new()).unwrap();
    assert_eq!((read(b.join("f.txt")).as_str(), names(&b)), ("new content", vec!["f.txt".to_owned()]));
}

#[test]
fn a_move_between_volumes_keeps_what_was_not_copied() {
    let (_tmp, a, b) = two_folders();
    fs::create_dir_all(a.join("d/bad")).unwrap();
    fs::create_dir_all(a.join("d/good")).unwrap();
    fs::write(a.join("d/good/1.txt"), "one").unwrap();
    fs::write(a.join("d/bad/2.txt"), "two").unwrap();
    fs::write(a.join("d/bad/locked.txt"), "three").unwrap();
    LocalVolume::new(&a).set_modified(&p("d/good/1.txt"), 1_000_000_000_000).unwrap();
    let src = Faulty { unreadable: Some("locked"), ..Faulty::on(&a) };
    let (dst, task) = (LocalVolume::new(&b), Task::new());
    let r = move_(&src, &[p("d")], &dst, &p(""), Conflict::Skip, false, &task).unwrap();

    assert_eq!((r.files, r.bytes, r.skipped.len()), (2, 6, 1));
    assert_eq!((r.skipped[0].path.as_str(), r.skipped[0].reason.code), ("d/bad/locked.txt", ErrorCode::AccessDenied));
    assert_eq!(names(a.join("d")), ["bad"]);
    assert_eq!(names(a.join("d/bad")), ["locked.txt"]);
    assert_eq!((read(b.join("d/good/1.txt")), names(b.join("d/bad"))), ("one".into(), vec!["2.txt".to_owned()]));
    assert_eq!(dst.stat(&p("d/good/1.txt")).unwrap().modified, Some(1_000_000_000_000));
    let done = task.progress();
    assert_eq!((done.files_done, done.bytes_done), (done.files_total, done.bytes_total));
}

#[test]
fn a_folder_never_goes_into_itself() {
    let (tmp, a, _) = two_folders();
    fs::create_dir(a.join("sub")).unwrap();
    let v = LocalVolume::new(tmp.path());
    for dir in ["a", "a/sub"] {
        let e = copy(&v, &[p("a")], &v, &p(dir), Conflict::KeepBoth, true, &Task::new()).unwrap_err();
        assert_eq!(e.code, ErrorCode::IntoItself);
        let e = move_(&v, &[p("a")], &v, &p(dir), Conflict::KeepBoth, true, &Task::new()).unwrap_err();
        assert_eq!(e.code, ErrorCode::IntoItself);
    }
    // The same folder seen from another volume.
    let e = copy(&v, &[p("a")], &LocalVolume::new(&a), &p("sub"), Conflict::Skip, false, &Task::new()).unwrap_err();
    assert_eq!(e.code, ErrorCode::IntoItself);
}

#[test]
fn an_item_onto_itself_is_untouched() {
    let (tmp, a, _) = two_folders();
    fs::write(a.join("f.txt"), "content").unwrap();
    let v = LocalVolume::new(tmp.path());
    let alias = LocalVolume::new(&a);
    for conflict in [Conflict::Skip, Conflict::Replace] {
        for (dst, dir, same) in [(&v, p("a"), true), (&alias, p(""), false)] {
            copy(&v, &[p("a/f.txt")], dst, &dir, conflict, same, &Task::new()).unwrap();
            move_(&v, &[p("a/f.txt")], dst, &dir, conflict, same, &Task::new()).unwrap();
            assert_eq!((read(a.join("f.txt")).as_str(), names(&a)), ("content", vec!["f.txt".to_owned()]));
        }
    }
    // An alias the engine cannot see beforehand, like a share also mounted by the system.
    let hidden = Faulty::on(&a);
    move_(&v, &[p("a/f.txt")], &hidden, &p(""), Conflict::Replace, false, &Task::new()).unwrap();
    assert_eq!((read(a.join("f.txt")).as_str(), names(&a)), ("content", vec!["f.txt".to_owned()]));
    fs::create_dir_all(a.join("d/empty/inside")).unwrap();
    for conflict in [Conflict::Skip, Conflict::Replace] {
        move_(&v, &[p("a/d")], &hidden, &p(""), conflict, false, &Task::new()).unwrap();
        assert!(a.join("d/empty/inside").is_dir());
    }
    fs::remove_dir_all(a.join("d")).unwrap();

    copy(&v, &[p("a/f.txt")], &v, &p("a"), Conflict::KeepBoth, true, &Task::new()).unwrap();
    assert_eq!(names(&a), ["f (2).txt", "f.txt"]);
}

#[test]
fn a_rename_merges_folders_and_never_loses_a_file() {
    let (tmp, a, b) = two_folders();
    fs::create_dir(a.join("d")).unwrap();
    fs::create_dir_all(b.join("d")).unwrap();
    fs::create_dir(tmp.path().join("target")).unwrap();
    fs::write(a.join("d/same.txt"), "from a").unwrap();
    fs::write(b.join("d/same.txt"), "from b").unwrap();
    fs::write(b.join("d/other.txt"), "other").unwrap();
    let v = LocalVolume::new(tmp.path());
    // Two sources with one name: the second must not replace the first.
    let r = move_(&v, &[p("a/d"), p("b/d")], &v, &p("target"), Conflict::Replace, true, &Task::new()).unwrap();
    assert_eq!(names(tmp.path().join("target/d")), ["other.txt", "same.txt"]);
    assert_eq!(read(tmp.path().join("target/d/same.txt")), "from a");
    assert_eq!((r.skipped.len(), r.skipped[0].path.as_str()), (1, "b/d/same.txt"));
    assert!(r.unmeasured);
    assert_eq!((names(&a), names(b.join("d"))), (vec![], vec!["same.txt".to_owned()]));
}

#[cfg(unix)]
#[test]
fn delete_does_not_follow_links() {
    let (tmp, a, b) = two_folders();
    fs::write(b.join("keep.txt"), "x").unwrap();
    fs::create_dir(a.join("deep")).unwrap();
    std::os::unix::fs::symlink(&b, a.join("deep/link")).unwrap();
    let v = LocalVolume::new(tmp.path());
    let r = delete(&v, &[p("a")], DeleteMode::Permanent, &Task::new()).unwrap();
    assert_eq!((r.files, r.skipped.len()), (1, 0));
    assert!(!a.exists());
    assert_eq!(names(&b), ["keep.txt"]);
}
