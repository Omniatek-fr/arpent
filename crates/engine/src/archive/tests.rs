use super::*;
use crate::{Entry, ReadStream, Space, WriteStream, fs::local::LocalVolume};
use std::{
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

const FORMATS: [ArchiveFormat; 2] = [ArchiveFormat::Zip, ArchiveFormat::SevenZ];

fn p(s: &str) -> RelPath {
    RelPath::parse(s).unwrap()
}

/// Pseudo-random, 6 bits out of 8: compresses by about a quarter.
fn noise(len: usize) -> Vec<u8> {
    let mut x = 0x9e37_79b9_u32;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8 & 0x3f
        })
        .collect()
}

fn sample(root: &Path) {
    let top = root.join("Été à la mer");
    fs::create_dir_all(top.join("dossier vide")).unwrap();
    fs::create_dir_all(top.join("photos/2019 – été")).unwrap();
    fs::write(top.join("vide.txt"), "").unwrap();
    fs::write(top.join("œuvre 🙂.txt"), "bonjour\n".repeat(2000)).unwrap();
    fs::write(top.join("photos/2019 – été/a.jpg"), noise(70_000)).unwrap();
    // Above the limit of what is read whole, both compressed and stored.
    fs::write(top.join("photos/grand.bin"), noise(8 << 20)).unwrap();
    fs::write(top.join("photos/grand.mp4"), noise(5 << 20)).unwrap();
    let v = LocalVolume::new(root);
    v.set_modified(&p("Été à la mer/œuvre 🙂.txt"), 1_234_567_891_000).unwrap();
    v.set_modified(&p("Été à la mer/photos/grand.bin"), 1_034_567_891_000).unwrap();
    v.set_modified(&p("Été à la mer/dossier vide"), 1_134_567_891_000).unwrap();
}

const SOURCE: &str = "Été à la mer";

/// `unzip` and `7z` are what proves that others can read the archives.
fn tools_missing() -> bool {
    let missing = ["unzip", "7z"].iter().any(|t| Command::new(t).output().is_err());
    if missing {
        eprintln!("skipped: unzip or 7z is not installed");
    }
    missing
}

fn run(command: &str, args: &[&str], dir: &Path) {
    let out = Command::new(command).args(args).current_dir(dir).env("LC_ALL", "C.UTF-8").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{command}: {text}");
    assert!(!text.to_lowercase().contains("warning"), "{command}: {text}");
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

fn listing(root: &Path, dir: &RelPath) -> Vec<(String, u64, Option<i64>)> {
    let v = LocalVolume::new(root);
    let tree = walk::walk(&v, dir, &Task::new()).unwrap();
    let seconds = |ms: Option<i64>| ms.map(|ms| ms.div_euclid(1000));
    // Windows updates the time of a folder some time after its content changed.
    let folder_time = |ms| if cfg!(windows) { None } else { seconds(ms) };
    let folders = tree.folders.iter().map(|(path, time)| (path.to_string(), 0, folder_time(*time)));
    let files = tree.files.iter().map(|f| (f.path.to_string(), f.size, seconds(v.stat(&f.path).unwrap().modified)));
    folders.chain(files).collect()
}

#[test]
fn independent_tools_read_the_same_tree() {
    if tools_missing() {
        return;
    }
    for format in FORMATS {
        let tmp = tempfile::tempdir().unwrap();
        sample(tmp.path());
        let v = LocalVolume::new(tmp.path());
        let task = Task::new();
        let plan = plan(&v, &p(SOURCE), format, &task).unwrap();
        assert_eq!(plan.suggested_name, format!("{SOURCE}.{}", format.extension()));
        assert_eq!(plan.files, 5);
        assert!(plan.already_compressed > 0.38 && plan.already_compressed < 0.40);

        let phases = std::cell::RefCell::new(Vec::new());
        let done =
            create(&v, &p(SOURCE), &plan.suggested_name, format, &task, &|x| phases.borrow_mut().push(x)).unwrap();
        assert_eq!(*phases.borrow(), [Phase::Working, Phase::Verifying]);
        assert!(done.report.can_delete_source);
        assert_eq!((done.report.files, done.report.source_bytes), (5, plan.bytes));
        let progress = task.progress();
        assert_eq!((progress.bytes_done, progress.bytes_total), (2 * plan.bytes, 2 * plan.bytes));
        assert_eq!(names(tmp.path()), [SOURCE, &plan.suggested_name]);

        let out = tempfile::tempdir().unwrap();
        let archive = tmp.path().join(&plan.suggested_name);
        let archive = archive.to_str().unwrap();
        run("7z", &["t", archive], out.path());
        match format {
            ArchiveFormat::Zip => run("unzip", &["-q", archive], out.path()),
            ArchiveFormat::SevenZ => run("7z", &["x", archive], out.path()),
        }
        run("diff", &["-r", tmp.path().join(SOURCE).to_str().unwrap(), SOURCE], out.path());
        assert_eq!(listing(tmp.path(), &p(SOURCE)), listing(out.path(), &p(SOURCE)));

        let again = create(&v, &p(SOURCE), &plan.suggested_name, format, &task, &|_| {}).unwrap_err();
        assert_eq!(again.code, ErrorCode::AlreadyExists);
        assert!(super::plan(&v, &p(SOURCE), format, &task).unwrap().suggested_name.contains(" (2)."));

        delete_source(&v, &p(SOURCE), &done.report.archive, &done.manifest, false, &Task::new()).unwrap();
        assert_eq!(names(tmp.path()), [plan.suggested_name]);
    }
}

#[test]
fn changed_source_is_not_deleted() {
    let tmp = tempfile::tempdir().unwrap();
    let v = LocalVolume::new(tmp.path());
    let changes: [fn(&Path); 5] = [
        |d| fs::write(d.join("a.txt"), "deux").unwrap(),
        |d| fs::write(d.join("b/new.txt"), "").unwrap(),
        |d| fs::create_dir(d.join("b/new")).unwrap(),
        |d| fs::remove_file(d.join("b/c.txt")).unwrap(),
        // Same size, another time.
        |d| LocalVolume::new(d).set_modified(&p("a.txt"), 1_000_000_000_000).unwrap(),
    ];
    for (i, change) in changes.into_iter().enumerate() {
        let source = tmp.path().join(format!("s{i}"));
        fs::create_dir_all(source.join("b")).unwrap();
        fs::write(source.join("a.txt"), "un").unwrap();
        fs::write(source.join("b/c.txt"), "trois").unwrap();
        let dir = p(&format!("s{i}"));
        let done = create(&v, &dir, &format!("s{i}.zip"), ArchiveFormat::Zip, &Task::new(), &|_| {}).unwrap();
        change(&source);
        let before = listing(tmp.path(), &dir);
        // The trash is not possible on every disk where tests run.
        for to_trash in [false, true].into_iter().filter(|t| !t || v.can_trash(&dir)) {
            let e = delete_source(&v, &dir, &done.report.archive, &done.manifest, to_trash, &Task::new()).unwrap_err();
            assert_eq!(e.code, ErrorCode::SourceChanged, "change {i}");
        }
        assert_eq!(listing(tmp.path(), &dir), before);
    }
}

#[cfg(unix)]
#[test]
fn incomplete_archive_keeps_the_source() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir(tmp.path().join("s")).unwrap();
    fs::write(tmp.path().join("s/a.txt"), "un").unwrap();
    std::os::unix::fs::symlink("a.txt", tmp.path().join("s/lien")).unwrap();
    let v = LocalVolume::new(tmp.path());
    let done = create(&v, &p("s"), "s.7z", ArchiveFormat::SevenZ, &Task::new(), &|_| {}).unwrap();
    assert!(!done.report.can_delete_source);
    assert_eq!(done.report.skipped[0].path, "s/lien");
    let e = delete_source(&v, &p("s"), &done.report.archive, &done.manifest, false, &Task::new()).unwrap_err();
    assert_eq!(e.code, ErrorCode::Unsupported);
    assert_eq!(names(&tmp.path().join("s")), ["a.txt", "lien"]);
}

/// A disk that lies when the archive is read back, that fills up, or on which a file
/// changes each time it is read.
struct Faulty {
    inner: LocalVolume,
    corrupt: bool,
    capacity: Option<u64>,
    restless: Option<&'static str>,
    toggle: AtomicBool,
    unremovable: Option<&'static str>,
}

struct Flipped {
    inner: Box<dyn ReadStream>,
    at: u64,
}
impl Read for Flipped {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let start = self.inner.stream_position()?;
        let n = self.inner.read(buf)?;
        if (start..start + n as u64).contains(&self.at) {
            buf[(self.at - start) as usize] ^= 1;
        }
        Ok(n)
    }
}
impl Seek for Flipped {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

struct Full {
    inner: Box<dyn WriteStream>,
    left: u64,
}
impl Write for Full {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() as u64 > self.left {
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.left -= buf.len() as u64;
        self.inner.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
impl Seek for Full {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}
impl WriteStream for Full {
    fn finish(self: Box<Self>) -> Result<()> {
        self.inner.finish()
    }
}

impl Volume for Faulty {
    fn space(&self) -> Result<Space> {
        self.inner.space()
    }
    fn list(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        self.inner.list(dir)
    }
    fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.inner.stat(path)
    }
    fn open_read(&self, file: &RelPath) -> Result<Box<dyn ReadStream>> {
        let inner = self.inner.open_read(file)?;
        if self.restless == Some(file.as_str()) {
            let odd = self.toggle.fetch_xor(true, Relaxed);
            self.inner.set_modified(file, 1_000_000_000_000 + odd as i64)?;
        }
        if self.corrupt && file.as_str().ends_with(".part") {
            return Ok(Box::new(Flipped { inner, at: self.stat(file)?.size / 2 }));
        }
        Ok(inner)
    }
    fn create_new(&self, file: &RelPath) -> Result<Box<dyn WriteStream>> {
        let inner = self.inner.create_new(file)?;
        Ok(match self.capacity {
            Some(left) => Box::new(Full { inner, left }),
            None => inner,
        })
    }
    fn create_dir(&self, dir: &RelPath) -> Result<()> {
        self.inner.create_dir(dir)
    }
    fn rename(&self, from: &RelPath, to: &RelPath) -> Result<()> {
        self.inner.rename(from, to)
    }
    fn remove_file(&self, file: &RelPath) -> Result<()> {
        if self.unremovable == Some(file.as_str()) {
            return Err(Error::new(ErrorCode::AccessDenied, "in use"));
        }
        self.inner.remove_file(file)
    }
    fn remove_dir(&self, dir: &RelPath) -> Result<()> {
        self.inner.remove_dir(dir)
    }
    fn set_modified(&self, path: &RelPath, unix_ms: i64) -> Result<()> {
        self.inner.set_modified(path, unix_ms)
    }
    fn windows_names(&self) -> bool {
        self.inner.windows_names()
    }
}

fn faulty(root: &Path) -> Faulty {
    let toggle = AtomicBool::new(false);
    Faulty { inner: LocalVolume::new(root), corrupt: false, capacity: None, restless: None, toggle, unremovable: None }
}

#[test]
fn interrupted_deletion_goes_on() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("s");
    fs::create_dir_all(source.join("b")).unwrap();
    for name in ["a", "b/c", "b/d"] {
        fs::write(source.join(name), name).unwrap();
    }
    let v = LocalVolume::new(tmp.path());
    let done = create(&v, &p("s"), "s.zip", ArchiveFormat::Zip, &Task::new(), &|_| {}).unwrap();
    let delete = |v: &dyn Volume, task: &Task| {
        delete_source(v, &p("s"), &done.report.archive, &done.manifest, false, task).map_err(|e| e.code)
    };

    // Refused at the first file: nothing is deleted, and nothing may be missing.
    let blocked = |name| Faulty { unremovable: Some(name), ..faulty(tmp.path()) };
    assert_eq!(delete(&blocked("s/a"), &Task::new()), Err(ErrorCode::AccessDenied));
    fs::rename(source.join("a"), tmp.path().join("a")).unwrap();
    assert_eq!(delete(&v, &Task::new()), Err(ErrorCode::SourceChanged));
    fs::rename(tmp.path().join("a"), source.join("a")).unwrap();

    assert_eq!(delete(&blocked("s/b/c"), &Task::new()), Err(ErrorCode::PartlyDeleted));
    assert!(!source.join("a").exists());
    let cancelled = Task::new();
    cancelled.cancel();
    assert_eq!(delete(&v, &cancelled), Err(ErrorCode::PartlyDeleted));
    fs::write(source.join("new"), "").unwrap();
    assert_eq!(delete(&v, &Task::new()), Err(ErrorCode::PartlyDeletedChanged));
    assert_eq!(names(&source.join("b")), ["c", "d"]);
    fs::remove_file(source.join("new")).unwrap();
    assert_eq!(delete(&v, &Task::new()), Ok(()));
    assert_eq!(names(tmp.path()), ["s.zip"]);
    // The last answer was lost: there is nothing left to do.
    assert_eq!(delete(&v, &Task::new()), Ok(()));
    fs::remove_file(tmp.path().join("s.zip")).unwrap();
    assert_eq!(delete(&v, &Task::new()), Err(ErrorCode::NotFound));
}

#[test]
fn failures_leave_only_the_source() {
    for format in FORMATS {
        // In the middle of the data, then while the end of the archive is written.
        let full = [100_000, 10 << 20].map(|n| (Some(n), ErrorCode::NoSpace));
        for (capacity, expected) in full.into_iter().chain([(None, ErrorCode::VerificationFailed)]) {
            let tmp = tempfile::tempdir().unwrap();
            sample(tmp.path());
            let before = listing(tmp.path(), &p(SOURCE));
            let v = Faulty { corrupt: capacity.is_none(), capacity, ..faulty(tmp.path()) };
            let e = create(&v, &p(SOURCE), "a.bin", format, &Task::new(), &|_| {}).unwrap_err();
            assert_eq!(e.code, expected, "{format:?} {e}");
            assert_eq!(names(tmp.path()), [SOURCE]);
            assert_eq!(listing(tmp.path(), &p(SOURCE)), before);
        }
        let tmp = tempfile::tempdir().unwrap();
        sample(tmp.path());
        let task = Task::new();
        let cancel = |phase| {
            if phase == Phase::Verifying {
                task.cancel()
            }
        };
        let e = create(&LocalVolume::new(tmp.path()), &p(SOURCE), "a.bin", format, &task, &cancel).unwrap_err();
        assert_eq!(e.code, ErrorCode::Cancelled);
        assert_eq!(names(tmp.path()), [SOURCE]);
    }
}

/// The largest file is given up after it was written twice, and what follows is smaller:
/// the archive must stay valid although it ends before the bytes already written.
#[test]
fn file_that_keeps_changing_is_skipped() {
    if tools_missing() {
        return;
    }
    for format in FORMATS {
        let tmp = tempfile::tempdir().unwrap();
        sample(tmp.path());
        // Small files are written last: without them, the archive ends with a large one.
        for small in ["vide.txt", "œuvre 🙂.txt", "photos/2019 – été/a.jpg"] {
            fs::remove_file(tmp.path().join(SOURCE).join(small)).unwrap();
        }
        let v = Faulty { restless: Some("Été à la mer/photos/grand.bin"), ..faulty(tmp.path()) };
        let task = Task::new();
        let done = create(&v, &p(SOURCE), "a.bin", format, &task, &|_| {}).unwrap();
        assert_eq!(done.report.files, 1);
        assert_eq!(done.report.skipped.len(), 1);
        assert_eq!(done.report.skipped[0].reason.code, ErrorCode::SourceChanged);
        assert!(!done.report.can_delete_source);
        assert_eq!(task.progress().bytes_done, task.progress().bytes_total);
        run("7z", &["t", "a.bin"], tmp.path());
        if format == ArchiveFormat::Zip {
            run("unzip", &["-tq", "a.bin"], tmp.path());
        }
    }
}

/// Slow: `cargo test --release -- --ignored over_4_gib`.
#[test]
#[ignore]
fn over_4_gib() {
    for format in FORMATS {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("s")).unwrap();
        for name in ["s/a.bin", "s/b.mp4"] {
            let mut f = fs::File::create(tmp.path().join(name)).unwrap();
            f.seek(SeekFrom::Start((4 << 30) + 12_345)).unwrap();
            f.write_all(b"the end").unwrap();
        }
        // Written last, beyond the reach of 32-bit offsets.
        fs::write(tmp.path().join("s/c.txt"), "small").unwrap();
        let v = LocalVolume::new(tmp.path());
        let done = create(&v, &p("s"), "s.bin", format, &Task::new(), &|_| {}).unwrap();
        assert!(done.report.can_delete_source);
        run("7z", &["t", "s.bin"], tmp.path());
        if format == ArchiveFormat::Zip {
            run("unzip", &["-tq", "s.bin"], tmp.path());
        }
    }
}
