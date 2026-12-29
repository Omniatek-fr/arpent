//! Against a throwaway Samba server, see `scripts/samba-essai.sh`. Skipped without `smbd`.
#![cfg(unix)]
use arpent_engine::{
    EntryKind, ErrorCode, ReadStream, RelPath, Task, Volume,
    fs::{
        local::LocalVolume,
        smb::{ShareInfo, SmbCredentials, SmbLogin, SmbServer, SmbVolume},
    },
    ops::{self, Conflict},
};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

struct Samba {
    dir: tempfile::TempDir,
    port: u16,
}

impl Samba {
    fn start(port: u16) -> Option<Self> {
        if !Command::new("smbd").arg("--version").output().is_ok_and(|o| o.status.success()) {
            eprintln!("skipped: smbd is not installed");
            return None;
        }
        let samba = Self { dir: tempfile::tempdir().unwrap(), port };
        samba.script("start");
        Some(samba)
    }
    fn script(&self, action: &str) {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/samba-essai.sh");
        let status = Command::new(script).arg(action).arg(self.dir.path()).arg(self.port.to_string()).status();
        assert!(status.unwrap().success(), "samba-essai.sh {action}");
    }
    fn disk(&self, share: &str) -> PathBuf {
        self.dir.path().join(share)
    }
    fn login(&self, login: SmbLogin) -> arpent_engine::Result<SmbServer> {
        SmbServer::connect("127.0.0.1", Some(self.port), login)
    }
    fn volume(&self) -> SmbVolume {
        self.login(user("essai", "essai-mdp")).unwrap().volume("prive").unwrap()
    }
}
impl Drop for Samba {
    fn drop(&mut self) {
        self.script("stop");
    }
}

fn user(name: &str, password: &str) -> SmbLogin {
    SmbLogin::User(SmbCredentials::new(name, password))
}
fn p(s: &str) -> RelPath {
    RelPath::parse(s).unwrap()
}
fn put(v: &SmbVolume, path: &str, data: &[u8]) {
    let mut w = v.create_new(&p(path)).unwrap();
    w.write_all(data).unwrap();
    w.finish().unwrap();
}
fn code<T>(r: arpent_engine::Result<T>) -> ErrorCode {
    r.err().expect("an error was expected").code
}
/// Bytes that differ from one block to the next.
fn sample(len: usize) -> Vec<u8> {
    let mut x = 1u64;
    let mut v = Vec::with_capacity(len + 8);
    while v.len() < len {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.truncate(len);
    v
}

#[test]
fn logins_and_shares() {
    let Some(samba) = Samba::start(14451) else { return };
    let named = samba.login(user("essai", "essai-mdp")).unwrap();
    let mut shares = named.shares().unwrap();
    shares.sort_by(|a, b| a.name.cmp(&b.name));
    let share = |name: &str, hidden| ShareInfo { name: name.into(), comment: String::new(), hidden };
    assert_eq!(shares, [share("cache$", true), share("invite", false), share("lecture", false), share("prive", false)]);
    assert_eq!(code(named.volume("absent")), ErrorCode::NotFound);

    assert_eq!(code(samba.login(user("essai", "faux"))), ErrorCode::BadCredentials);
    // This server takes unknown users for guests: that must not look like a success.
    assert_eq!(code(samba.login(user("inconnu", "x"))), ErrorCode::BadCredentials);
    assert!(samba.login(user(r"ESSAI\essai", "essai-mdp")).is_ok());

    let guest = samba.login(SmbLogin::Guest).unwrap();
    assert_eq!(guest.shares().unwrap().len(), 4);
    assert!(guest.volume("invite").unwrap().list(&RelPath::root()).unwrap().is_empty());
    assert_eq!(code(guest.volume("prive")), ErrorCode::AuthRequired);
    assert_eq!(code(guest.volume("lecture").unwrap().create_dir(&p("x"))), ErrorCode::AccessDenied);

    let (a, b) = (named.volume("prive").unwrap(), named.volume("invite").unwrap());
    // None with this version of Samba; never two different answers for one disk.
    assert_eq!(a.volume_identity(), b.volume_identity());
    assert_eq!(a.space().unwrap().total, b.space().unwrap().total);
    assert!(!format!("{:?}", user("essai", "essai-mdp")).contains("mdp"));
}

#[test]
fn large_file_round_trip() {
    let Some(samba) = Samba::start(14452) else { return };
    let v = samba.volume();
    let mut data = sample((20 << 20) + 12_345);
    let mut w = v.create_new(&p("gros.bin")).unwrap();
    for part in data.chunks(700_001) {
        w.write_all(part).unwrap();
    }
    // As a zip writer does: go back to a header, then on to the end.
    let end = w.stream_position().unwrap();
    for at in [10, 5 << 20, data.len() - 3] {
        w.seek(SeekFrom::Start(at as u64)).unwrap();
        w.write_all(b"abc").unwrap();
        data[at..at + 3].copy_from_slice(b"abc");
    }
    assert_eq!(w.seek(SeekFrom::End(0)).unwrap(), end);
    w.write_all(b"fin").unwrap();
    data.extend_from_slice(b"fin");
    w.finish().unwrap();
    assert!(fs::read(samba.disk("prive/gros.bin")).unwrap() == data, "the file on the server differs");

    let mut r = v.open_read(&p("gros.bin")).unwrap();
    let mut back = Vec::new();
    r.read_to_end(&mut back).unwrap();
    assert!(back == data, "the file read back differs");
    assert_eq!(r.read(&mut [0; 10]).unwrap(), 0);
    for at in [19 << 20, 3, 3 << 20, (3 << 20) + 900_000, data.len() - 5, 0] {
        r.seek(SeekFrom::Start(at as u64)).unwrap();
        let mut some = vec![0; 2_000_000.min(data.len() - at)];
        r.read_exact(&mut some).unwrap();
        assert!(some == data[at..at + some.len()], "wrong data at {at}");
    }
    r.seek(SeekFrom::End(10)).unwrap();
    assert_eq!(r.read(&mut [0; 10]).unwrap(), 0);
}

#[test]
fn names_and_changes() {
    let Some(samba) = Samba::start(14453) else { return };
    let v = samba.volume();
    let root = RelPath::root();
    put(&v, "a.txt", b"un");
    put(&v, "b.txt", b"deux");
    assert_eq!(code(v.create_new(&p("a.txt"))), ErrorCode::AlreadyExists);
    assert_eq!(code(v.rename(&p("a.txt"), &p("b.txt"))), ErrorCode::AlreadyExists);
    assert_eq!(fs::read(samba.disk("prive/b.txt")).unwrap(), b"deux");
    v.rename(&p("a.txt"), &p("A.txt")).unwrap();
    assert!(v.list(&root).unwrap().iter().any(|e| e.name == "A.txt"));

    v.create_dir(&p("été 🙂")).unwrap();
    assert_eq!(code(v.create_dir(&p("été 🙂"))), ErrorCode::AlreadyExists);
    v.rename(&p("A.txt"), &p("été 🙂/naïf 🎈.txt")).unwrap();
    assert!(samba.disk("prive/été 🙂/naïf 🎈.txt").exists());
    v.set_modified(&p("été 🙂/naïf 🎈.txt"), 1_000_000_000_123).unwrap();
    let listed = v.list(&p("été 🙂")).unwrap();
    assert_eq!(listed, [v.stat(&p("été 🙂/naïf 🎈.txt")).unwrap()]);
    let e = &listed[0];
    assert_eq!((e.name.as_str(), e.size, e.kind), ("naïf 🎈.txt", 2, EntryKind::File));
    assert_eq!(e.modified, Some(1_000_000_000_123));

    assert_eq!(code(v.remove_dir(&p("été 🙂"))), ErrorCode::NotEmpty);
    assert_eq!(code(v.remove_file(&p("été 🙂"))), ErrorCode::Unsupported);
    assert!(samba.disk("prive/été 🙂/naïf 🎈.txt").exists());
    // Read-only attribute.
    let mut mode = fs::metadata(samba.disk("prive/b.txt")).unwrap().permissions();
    mode.set_readonly(true);
    fs::set_permissions(samba.disk("prive/b.txt"), mode).unwrap();
    v.remove_file(&p("b.txt")).unwrap();
    v.remove_file(&p("été 🙂/naïf 🎈.txt")).unwrap();
    v.remove_dir(&p("été 🙂")).unwrap();
    assert!(v.list(&root).unwrap().is_empty());
    assert_eq!(code(v.stat(&p("b.txt"))), ErrorCode::NotFound);
    assert_eq!(code(v.list(&p("rien/du/tout"))), ErrorCode::NotFound);
    // Would mean another folder, or a hidden stream.
    assert_eq!(code(v.stat(&p(r"a\..\..\x"))), ErrorCode::InvalidName);
    assert_eq!(code(v.create_new(&p("a:b"))), ErrorCode::InvalidName);

    // An abandoned file can be removed at once, with its folder.
    v.create_dir(&p("d")).unwrap();
    let mut w = v.create_new(&p("d/abandon")).unwrap();
    w.write_all(&sample(9 << 20)).unwrap();
    drop(w);
    v.remove_file(&p("d/abandon")).unwrap();
    v.remove_dir(&p("d")).unwrap();
    assert!(!samba.disk("prive/d").exists());
}

/// Samba shows a link to a folder as a folder: deleting it must not empty its target.
#[test]
fn links_followed_by_the_server() {
    let Some(samba) = Samba::start(14458) else { return };
    let disk = samba.disk("prive");
    std::fs::create_dir_all(disk.join("keep/sub")).unwrap();
    std::fs::write(disk.join("keep/sub/precious.txt"), "x").unwrap();
    std::fs::create_dir_all(disk.join("old/real")).unwrap();
    std::fs::write(disk.join("old/real/a.txt"), "a").unwrap();
    std::os::unix::fs::symlink("../keep/sub", disk.join("old/link")).unwrap();
    let v = samba.volume();
    assert_eq!(code(v.list_own(&p("old/link"))), ErrorCode::Unsupported);
    assert_eq!(v.list_own(&p("old/real")).unwrap().len(), 1);
    let report = ops::delete(&v, &[p("old")], ops::DeleteMode::Permanent, &Task::new()).unwrap();
    assert_eq!(report.skipped.len(), 1);
    assert!(disk.join("keep/sub/precious.txt").exists());
    assert!(!disk.join("old/real").exists());

    // What is inside a link is somewhere else too.
    let inside = [p("old/link/precious.txt")];
    let report = ops::delete(&v, &inside, ops::DeleteMode::Permanent, &Task::new()).unwrap();
    assert_eq!((report.files, report.skipped.len()), (0, 1));
    assert!(disk.join("keep/sub/precious.txt").exists());

    // A link next to its target. Nothing tells which one is the link.
    let backup = disk.join("backups/2026-12/a.txt");
    fs::create_dir_all(backup.parent().unwrap()).unwrap();
    fs::write(&backup, "a").unwrap();
    fs::create_dir_all(disk.join("backups/other/deep")).unwrap();
    assert_eq!(v.list_own(&p("backups")).unwrap().len(), 2);
    assert_eq!(v.list_own(&p("backups/2026-12")).unwrap().len(), 1);
    // Made after the engine saw the folder.
    std::os::unix::fs::symlink("2026-12", disk.join("backups/latest")).unwrap();
    for name in ["backups/latest", "backups/2026-12"] {
        let report = ops::delete(&v, &[p(name)], ops::DeleteMode::Permanent, &Task::new()).unwrap();
        assert_eq!((report.files, report.skipped.len()), (0, 1), "{name}");
        assert!(report.skipped[0].reason.detail.contains("are the same on the server"), "{:?}", report.skipped);
    }
    let local = tempfile::tempdir().unwrap();
    let to = LocalVolume::new(local.path());
    ops::move_(&v, &[p("backups")], &to, &p(""), Conflict::Skip, false, &Task::new()).unwrap();
    let report = ops::delete(&v, &[p("backups")], ops::DeleteMode::Permanent, &Task::new()).unwrap();
    assert_eq!(report.skipped.len(), 2);
    assert!(backup.exists() && !disk.join("backups/other").exists());
    assert!(local.path().join("backups/other/deep").is_dir());
    // The files inside the real folder can still go.
    ops::delete(&v, &[p("backups/2026-12/a.txt")], ops::DeleteMode::Permanent, &Task::new()).unwrap();
    assert!(!backup.exists());
}

/// Samba 4.12 to 4.15 can give one identifier to several folders created at the same moment,
/// and writes it on the disk: those are not links.
#[cfg(target_os = "linux")]
#[test]
fn folders_with_the_same_identifier() {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let Some(samba) = Samba::start(14460) else { return };
    let v = samba.volume();
    for (dir, file) in [("one", "one/a.txt"), ("two", "two/b.txt")] {
        v.create_dir(&p(dir)).unwrap();
        put(&v, file, b"x");
    }
    let path = |name: &str| CString::new(samba.disk("prive").join(name).as_os_str().as_bytes()).unwrap();
    let (key, mut value) = (c"user.DOSATTRIB", [0u8; 1024]);
    // SAFETY: valid C strings, and a buffer of the size given.
    let copied = unsafe {
        let n = libc::getxattr(path("one").as_ptr(), key.as_ptr(), value.as_mut_ptr().cast(), value.len());
        n > 0 && libc::setxattr(path("two").as_ptr(), key.as_ptr(), value.as_ptr().cast(), n as usize, 0) == 0
    };
    if !copied {
        eprintln!("skipped: this server does not keep identifiers on the disk");
        return;
    }
    assert_eq!(v.list_own(&p("one")).unwrap()[0].name, "a.txt");
    assert_eq!(v.list_own(&p("two")).unwrap()[0].name, "b.txt");
}

/// Samba gives a short alias to the names that Windows refuses.
#[test]
fn aliases_stay_where_they_are() {
    let Some(samba) = Samba::start(14459) else { return };
    let disk = samba.disk("prive/films");
    fs::create_dir_all(disk.join("Dossier: x")).unwrap();
    let names = ["Alien: le retour.mkv", "Qui ?.txt", "fin.", "Été: a.mkv", "aux"];
    for name in names {
        fs::write(disk.join(name), "x").unwrap();
    }
    fs::write(disk.join("normal.txt"), "x").unwrap();
    let v = samba.volume();
    let listed = v.list(&p("films")).unwrap();
    let aliases: Vec<_> = listed.iter().filter(|e| v.is_alias(&e.name)).collect();
    assert_eq!((listed.len(), aliases.len()), (7, 6), "{listed:?}");

    let local = tempfile::tempdir().unwrap();
    let to = LocalVolume::new(local.path());
    let selected = p("films").join(&aliases[0].name).unwrap();
    let report = ops::copy(&v, &[selected], &to, &p(""), Conflict::Skip, false, &Task::new()).unwrap();
    assert_eq!((report.files, report.skipped.len()), (0, 1));
    let report = ops::move_(&v, &[p("films")], &to, &p(""), Conflict::Skip, false, &Task::new()).unwrap();
    assert_eq!((report.files, report.skipped.len()), (1, 6));
    assert!(names.iter().all(|n| disk.join(n).exists()));

    // Inside the share, the server knows the real names.
    v.create_dir(&p("ailleurs")).unwrap();
    ops::move_(&v, &[p("films")], &v, &p("ailleurs"), Conflict::Skip, true, &Task::new()).unwrap();
    assert!(samba.disk("prive/ailleurs/films/Dossier: x").exists());
    let report = ops::delete(&v, &[p("ailleurs")], ops::DeleteMode::Permanent, &Task::new()).unwrap();
    assert!(report.skipped.is_empty() && !samba.disk("prive/ailleurs").exists(), "{:?}", report.skipped);
}

#[test]
fn large_folders_and_threads() {
    let Some(samba) = Samba::start(14454) else { return };
    let v = samba.volume();
    for d in 0..16 {
        let dir = samba.disk(&format!("prive/d{d}"));
        fs::create_dir(&dir).unwrap();
        for f in 0..100 {
            fs::write(dir.join(format!("fichier au nom assez long {f}")), "x").unwrap();
        }
    }
    let dir = samba.disk("prive/beaucoup");
    fs::create_dir(&dir).unwrap();
    for f in 0..5000 {
        fs::write(dir.join(format!("fichier {f}")), "x").unwrap();
    }
    let names: HashSet<_> = v.list(&p("beaucoup")).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names.len(), 5000);

    std::thread::scope(|s| {
        for t in 0..8 {
            let v = &v;
            s.spawn(move || {
                for n in 0..60 {
                    assert_eq!(v.list(&p(&format!("d{}", (n + t) % 16))).unwrap().len(), 100);
                }
            });
        }
    });

    // As the application does: a call from a thread of another tokio runtime.
    let other = tokio::runtime::Builder::new_multi_thread().worker_threads(1).build().unwrap();
    let found = other.block_on(other.spawn(async move {
        let mut r = v.open_read(&p("d0/fichier au nom assez long 1")).unwrap();
        let mut text = String::new();
        r.read_to_string(&mut text).unwrap();
        drop(r);
        text
    }));
    assert_eq!(found.unwrap(), "x");
}

#[test]
fn server_stops_and_comes_back() {
    let Some(samba) = Samba::start(14455) else { return };
    let v = samba.volume();
    let data = sample(64 << 20);
    put(&v, "gros.bin", &data);
    let mut r = v.open_read(&p("gros.bin")).unwrap();
    let mut w = v.create_new(&p("copie.bin")).unwrap();
    r.read_exact(&mut vec![0; 1000]).unwrap();
    w.write_all(&data[..3 << 20]).unwrap();

    samba.script("stop");
    let start = Instant::now();
    let read = r.read_to_end(&mut Vec::new()).map_err(arpent_engine::Error::from);
    assert_eq!(code(read), ErrorCode::Unreachable);
    let written = w.write_all(&data).map_err(arpent_engine::Error::from);
    assert_eq!(code(written), ErrorCode::Unreachable);
    assert_eq!(code(w.finish()), ErrorCode::Unreachable);
    drop(r);
    assert_eq!(code(v.list(&RelPath::root())), ErrorCode::Unreachable);
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());

    std::thread::sleep(Duration::from_millis(500));
    samba.script("start");
    assert_eq!(v.list(&RelPath::root()).unwrap().len(), 2);
    // A connection cut while nobody was using it: the next call does not notice.
    samba.script("stop");
    std::thread::sleep(Duration::from_millis(500));
    samba.script("start");
    assert_eq!(v.stat(&p("gros.bin")).unwrap().size, data.len() as u64);
}

/// Takes more than a minute: `cargo test --release --test smb -- --ignored --nocapture`.
#[test]
#[ignore]
fn server_frozen() {
    let Some(samba) = Samba::start(14456) else { return };
    let v = samba.volume();
    let pid = fs::read_to_string(samba.dir.path().join("etat/smbd.pid")).unwrap();
    let signal = |s: &str| {
        // The daemon leads the group of the processes that serve the connections.
        Command::new("sh").args(["-c", &format!("kill -s {s} -- -{}", pid.trim())]).status().unwrap();
    };
    signal("STOP");
    let start = Instant::now();
    let r = v.list(&RelPath::root());
    signal("CONT");
    assert_eq!(code(r), ErrorCode::Unreachable);
    println!("frozen server reported after {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(45));
}

#[test]
#[ignore]
fn throughput() {
    let Some(samba) = Samba::start(14457) else { return };
    let v = samba.volume();
    let data = sample(64 << 20);
    let total = 512.0;
    let rate = |start: Instant| total / start.elapsed().as_secs_f64();
    let start = Instant::now();
    let mut w = v.create_new(&p("debit.bin")).unwrap();
    for _ in 0..8 {
        w.write_all(&data).unwrap();
    }
    println!("write, before the flush to disk: {:.0} MiB/s", rate(start));
    w.finish().unwrap();
    println!("write, flushed to disk: {:.0} MiB/s", rate(start));
    let start = Instant::now();
    let mut r: Box<dyn ReadStream> = v.open_read(&p("debit.bin")).unwrap();
    let mut buf = vec![0; 1 << 20];
    while r.read(&mut buf).unwrap() > 0 {}
    println!("read: {:.0} MiB/s", rate(start));
}
