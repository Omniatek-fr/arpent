//! The whole path of a user, on a throwaway Samba server.
use super::*;
use crate::{
    duplicates::{DuplicateParams, PairSide, SetAsideRequest},
    jobs::JobState,
    servers::{Credentials, ServerAccess, ServerState},
};
use arpent_engine::{
    ReadStream, Space, WriteStream,
    discovery::{DiscoverySource, FoundServer},
};
use std::{path::Path, process::Command, time::Instant};

/// Each test has its port: they run at the same time.
struct Samba(tempfile::TempDir, u16);
impl Samba {
    fn start(port: u16) -> Option<Self> {
        if !Command::new("smbd").arg("--version").output().is_ok_and(|o| o.status.success()) {
            eprintln!("skipped: smbd is not installed");
            return None;
        }
        let samba = Self(tempfile::tempdir().unwrap(), port);
        samba.run("start");
        Some(samba)
    }
    fn run(&self, action: &str) {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/samba-essai.sh");
        let port = self.1.to_string();
        assert!(Command::new(script).arg(action).arg(self.0.path()).arg(port).status().unwrap().success());
    }
    fn address(&self) -> String {
        format!("127.0.0.1:{}", self.1)
    }
}
impl Drop for Samba {
    fn drop(&mut self) {
        self.run("stop");
    }
}

fn new_core(home: &Path) -> Arc<Core> {
    let folders = Folders { data: home.join("data"), cache: home.join("cache") };
    Core::new(Store::open(home.join("config")), folders, |_| {}, |_| {}, || {}, |_| Ok(()))
}

fn wait(core: &Core, id: u64) -> Job {
    let start = Instant::now();
    loop {
        let job = core.jobs.list().into_iter().find(|j| j.id == id).unwrap();
        if job.state != JobState::Running {
            return job;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{job:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn at(location: &str, path: &str) -> Target {
    Target { location: location.into(), path: RelPath::parse(path).unwrap() }
}

fn typed(password: &str, address: Option<String>) -> Option<Credentials> {
    Some(Credentials { username: "essai".into(), password: password.into(), remember: false, address })
}

#[test]
fn from_login_to_deleted_source() {
    let Some(samba) = Samba::start(14480) else { return };
    let share = samba.0.path().join("prive");
    fs::create_dir_all(share.join("photos/été")).unwrap();
    fs::write(share.join("photos/été/a.txt"), "a".repeat(100_000)).unwrap();
    fs::write(share.join("photos/b.txt"), "b".repeat(50_000)).unwrap();
    // The same folder seen through another share.
    std::fs::write(samba.0.path().join("invite/free.txt"), "x").unwrap();

    let home = tempfile::tempdir().unwrap();
    let core = new_core(home.path());
    let server = core.servers.add(&samba.address()).unwrap();
    assert_eq!(server.shares.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["invite", "lecture", "prive"]);
    let groups: HashSet<_> = server.shares.iter().filter_map(|s| s.space.and(s.space_group.clone())).collect();
    assert_eq!(groups.len(), 1, "one disk: {:?}", server.shares);

    // A wrong password changes nothing to the connection that works.
    let state = || core.servers.list().into_iter().map(|s| (s.state, s.access)).next().unwrap();
    assert_eq!(core.servers.connect(&server.id, typed("wrong", None)).unwrap_err().code, ErrorCode::BadCredentials);
    assert_eq!(state(), (ServerState::Connected, ServerAccess::Guest));
    let server = core.servers.connect(&server.id, typed("essai-mdp", None)).unwrap();
    let place = server.shares.iter().find(|s| s.label == "prive").unwrap().id.clone();

    assert_eq!(core.servers.connect(&server.id, typed("wrong", None)).unwrap_err().code, ErrorCode::BadCredentials);
    assert_eq!(state(), (ServerState::Connected, ServerAccess::Session));

    let job = wait(&core, core.start_scan(&place).unwrap());
    assert_eq!(job.state, JobState::Done, "{job:?}");
    let listed = core.list(&at(&place, "")).unwrap();
    assert_eq!(listed.iter().find(|e| e.entry.name == "photos").unwrap().total, Some(150_000));

    // The same folder through the share and through the disk, whose capacities can differ.
    let inside = at("local:/", share.join("photos/été").to_str().unwrap().trim_start_matches('/'));
    let sources = vec![at(&place, "photos")];
    let copy = core.start_transfer(TransferKind::Copy, sources, inside, Conflict::Skip).unwrap();
    let copy = wait(&core, copy);
    assert_eq!(copy.error.as_ref().map(|e| e.code), Some(ErrorCode::IntoItself), "{copy:?}");

    // Refused once the folder changed, then accepted on a new archive.
    let first = wait(&core, core.start_archive(at(&place, "photos"), "one.zip".into(), ArchiveFormat::Zip).unwrap());
    assert!(first.archive.as_ref().unwrap().can_delete_source, "{first:?}");
    fs::write(share.join("photos/new.txt"), "new").unwrap();
    let refused = wait(&core, core.delete_archive_source(first.id).unwrap());
    assert_eq!(refused.error.unwrap().code, ErrorCode::SourceChanged);
    assert!(share.join("photos/b.txt").exists());

    let second = wait(&core, core.start_archive(at(&place, "photos"), "two.7z".into(), ArchiveFormat::SevenZ).unwrap());
    #[cfg(unix)]
    {
        // Stopped in the middle, then started again.
        use std::os::unix::fs::PermissionsExt;
        let protect = |mode| fs::set_permissions(share.join("photos/été"), fs::Permissions::from_mode(mode)).unwrap();
        protect(0o555);
        let stopped = wait(&core, core.delete_archive_source(second.id).unwrap());
        assert_eq!(stopped.error.unwrap().code, ErrorCode::PartlyDeleted);
        assert!(!share.join("photos/b.txt").exists() && share.join("photos/été/a.txt").exists());
        protect(0o755);
    }
    let deleted = wait(&core, core.delete_archive_source(second.id).unwrap());
    assert_eq!(deleted.state, JobState::Done, "{deleted:?}");
    assert!(!share.join("photos").exists() && share.join("two.7z").exists());
    assert!(core.delete_archive_source(second.id).is_err());

    // The scan followed, and a new start finds it again, with the server off.
    let bytes = fs::metadata(share.join("one.zip")).unwrap().len() + fs::metadata(share.join("two.7z")).unwrap().len();
    assert_eq!(core.scan_info(&place).unwrap().info.bytes, bytes);
    core.close();
    let saved = fs::read_to_string(home.path().join("config/settings.json")).unwrap();
    assert!(!saved.contains("essai-mdp"));
    samba.run("stop");
    assert_eq!(core.list(&at(&place, "")).unwrap_err().code, ErrorCode::Unreachable);
    assert_eq!(state().0, ServerState::Offline);
    drop(core);
    let core = new_core(home.path());
    assert_eq!(core.scan_info(&place).unwrap().info.bytes, bytes);
    assert_eq!(core.servers.list()[0].shares.len(), 3);
}

/// The whole way, on a share where a link followed by the server shows files twice.
#[cfg(unix)]
#[test]
fn from_duplicates_to_free_space() {
    let Some(samba) = Samba::start(14484) else { return };
    let share = samba.0.path().join("prive");
    let text = "a".repeat(300_000);
    for path in ["photos/2019/a.jpg", "old/pc/photos/2019/a.jpg", "photos/b.jpg", "old/pc/photos/b.jpg", "alone/c.jpg"]
    {
        fs::create_dir_all(share.join(path).parent().unwrap()).unwrap();
        fs::write(share.join(path), format!("{}{text}", path.rsplit('/').next().unwrap())).unwrap();
    }
    std::os::unix::fs::symlink("alone", share.join("link")).unwrap();
    // A link to a file, and a second name: to set them aside would free nothing.
    std::os::unix::fs::symlink("../alone/c.jpg", share.join("photos/c.jpg")).unwrap();
    // Its target is in a folder that is never searched.
    fs::create_dir(share.join("#recycle")).unwrap();
    fs::write(share.join("#recycle/e.jpg"), format!("e.jpg{text}")).unwrap();
    std::os::unix::fs::symlink("../#recycle/e.jpg", share.join("alone/e.jpg")).unwrap();
    fs::write(share.join("alone/e (1).jpg"), format!("e.jpg{text}")).unwrap();
    fs::hard_link(share.join("alone/c.jpg"), share.join("old/c.jpg")).unwrap();
    let home = tempfile::tempdir().unwrap();
    let core = new_core(home.path());
    let server = core.servers.add(&samba.address()).unwrap();
    let server = core.servers.connect(&server.id, typed("essai-mdp", None)).unwrap();
    let place = server.shares.iter().find(|s| s.label == "prive").unwrap().id.clone();

    let search = || {
        let params = DuplicateParams { places: vec![at(&place, "")], min_size: 1000, across: false };
        let job = wait(&core, core.start_duplicates(params).unwrap());
        assert_eq!(job.state, JobState::Done, "{job:?}");
        assert!(job.report.unwrap().skipped.is_empty());
        core.duplicates().unwrap()
    };
    let found = search();
    assert_eq!((found.groups, found.pairs.len()), (2, 1), "{found:?}");
    let pair = &found.pairs[0];
    assert_eq!((pair.a.path.as_str(), pair.b.path.as_str(), pair.files), ("photos", "old/pc/photos", 2));
    assert_eq!((pair.files_in_a, pair.files_in_b), (Some(3), Some(2)));

    let request = SetAsideRequest::Pair { search: found.search, pair: pair.id, side: PairSide::B };
    assert_eq!(core.plan_set_aside(&request).unwrap().files, 2);
    let job = wait(&core, core.set_aside(&request).unwrap());
    assert_eq!(job.report.map(|r| (r.files, r.skipped.len())), Some((2, 0)));
    assert_eq!(core.duplicates().unwrap().groups, 0);
    assert_eq!(core.set_aside(&request).unwrap_err().code, ErrorCode::NotFound);
    let files = |path: &str| core.scan(&place).and_then(|s| read(&s.tree).lookup(&at("", path).path)).map(|t| t.files);
    assert_eq!((files("old"), files("Arpent-duplicates"), files("")), (Some(1), Some(2), Some(13)));

    let batch = core.aside_batches().remove(0);
    assert_eq!(wait(&core, core.restore_aside(batch.id).unwrap()).state, JobState::Done);
    assert_eq!((files("old"), files("Arpent-duplicates")), (Some(3), None));
    assert!(share.join("old/pc/photos/2019/a.jpg").exists());

    // The link is in the folder to search, and its target is not.
    fs::create_dir(share.join("other")).unwrap();
    fs::copy(share.join("alone/c.jpg"), share.join("photos/copy.jpg")).unwrap();
    let params = |path: &str| DuplicateParams { places: vec![at(&place, path)], min_size: 1000, across: false };
    wait(&core, core.start_scan(&place).unwrap());
    assert_eq!(wait(&core, core.start_duplicates(params("photos")).unwrap()).state, JobState::Done);
    assert_eq!(core.duplicates().unwrap().groups, 0);
    assert_eq!(
        wait(&core, core.start_duplicates(params("absent")).unwrap()).error.map(|e| e.code),
        Some(ErrorCode::NotFound)
    );
    fs::remove_file(share.join("photos/copy.jpg")).unwrap();
    // Created since the scan.
    fs::create_dir_all(share.join("new/deep")).unwrap();
    for name in ["new/deep/1", "new/deep/2"] {
        fs::write(share.join(name), "n".repeat(5000)).unwrap();
    }
    assert_eq!(wait(&core, core.start_duplicates(params("new/deep")).unwrap()).state, JobState::Done);
    assert_eq!(core.duplicates().unwrap().groups, 1);
    fs::remove_dir_all(share.join("new")).unwrap();

    let found = search();
    let request = SetAsideRequest::Pair { search: found.search, pair: found.pairs[0].id, side: PairSide::B };
    wait(&core, core.set_aside(&request).unwrap());
    fs::write(share.join("photos/b.jpg"), "changed").unwrap();
    let batch = core.aside_batches().remove(0);
    let job = wait(&core, core.empty_aside(batch.id.clone()).unwrap());
    let report = job.report.unwrap();
    assert_eq!((report.files, report.skipped[0].reason.code), (1, ErrorCode::NoOtherCopy));
    assert!(share.join(batch.folder).join("old/pc/photos/b.jpg").exists());
    assert!(share.join("photos/2019/a.jpg").exists() && share.join("alone/c.jpg").exists());

    // Nothing of a forgotten server stays.
    let hashes = || fs::read_dir(home.path().join("data/hashes")).map_or(0, |d| d.count());
    assert_eq!(hashes(), 1);
    core.forget_server(&server.id).unwrap();
    assert!(core.duplicates().is_none() && hashes() == 0);
}

/// Two shares that lead to the same folder must not make a move delete the only copy.
#[test]
fn same_folder_by_two_ways() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("a/sub")).unwrap();
    fs::write(tmp.path().join("a/f"), "x").unwrap();
    let whole = arpent_engine::fs::local::LocalVolume::new(tmp.path());
    let inside = arpent_engine::fs::local::LocalVolume::new(tmp.path().join("a"));
    let p = |s: &str| RelPath::parse(s).unwrap();
    let ask = |sources: &[RelPath], to: &str| refuse_same_folder(&whole, sources, &inside, &p(to), false, &Task::new());
    assert_eq!(ask(&[p("a/f")], "").unwrap_err().code, ErrorCode::IntoItself);
    assert_eq!(ask(&[p("a")], "sub").unwrap_err().code, ErrorCode::IntoItself);
    assert!(ask(&[p("a/f")], "sub").is_ok());
    assert_eq!(fs::read_dir(tmp.path().join("a")).unwrap().count(), 2);
}

/// Anybody can announce a name: a password only goes where the user saw that it goes.
#[test]
fn new_address_needs_consent() {
    let Some(first) = Samba::start(14481) else { return };
    let Some(second) = Samba::start(14482) else { return };
    let home = tempfile::tempdir().unwrap();
    let core = new_core(home.path());
    let announce = |name: &str, samba: &Samba| {
        core.servers.found(FoundServer {
            name: name.into(),
            addresses: vec!["127.0.0.1".parse().unwrap()],
            port: Some(samba.1),
            source: DiscoverySource::Mdns,
        })
    };
    let server = |id: &str| core.servers.list().into_iter().find(|s| s.id == id).unwrap();

    // A name that looks like an address does not replace the address that the user types.
    announce("127.0.0.2:14479", &second);
    assert_eq!(core.servers.connect("127.0.0.2:14479", None).unwrap().address, second.address());
    let added = core.servers.add("127.0.0.2:14479").unwrap();
    assert_eq!((added.address.as_str(), added.state, added.shares.len()), ("127.0.0.2:14479", ServerState::Offline, 0));

    let id = "imac 24/7";
    announce("iMac 24/7", &first);
    core.servers.connect(id, typed("essai-mdp", None)).unwrap();
    let share = at(&format!("smb:{id}/prive"), "");
    core.list(&share).unwrap();
    first.run("stop");
    announce("iMac 24/7", &second);
    assert_eq!(server(id).seen_at, None);
    assert_eq!(core.list(&share).unwrap_err().code, ErrorCode::Unreachable);
    assert_eq!(server(id).seen_at, Some(second.address()));
    // Not even as a guest, however many times it is asked.
    for _ in 0..2 {
        assert_eq!(core.list(&share).unwrap_err().code, ErrorCode::AuthRequired);
        assert_eq!(server(id).address, first.address());
    }
    assert_eq!(core.servers.connect(id, typed("essai-mdp", None)).unwrap_err().code, ErrorCode::Unreachable);
    let there = core.servers.connect(id, typed("essai-mdp", Some(second.address()))).unwrap();
    assert_eq!((there.address, there.seen_at), (second.address(), None));
    core.list(&share).unwrap();
}

/// No keyring here, or one that does not know this server.
#[test]
fn saved_account_is_not_replaced_by_a_guest() {
    let Some(samba) = Samba::start(14483) else { return };
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config/settings.json");
    fs::create_dir(home.path().join("config")).unwrap();
    let address = samba.address();
    fs::write(&file, format!(r#"{{"servers":[{{"id":"n","name":"n","address":"{address}","username":"essai"}}]}}"#))
        .unwrap();
    let core = new_core(home.path());
    assert_eq!(core.servers.connect("n", None).unwrap_err().code, ErrorCode::AuthRequired);
    core.servers.save_settings(core.servers.settings()).unwrap();
    assert!(fs::read_to_string(&file).unwrap().contains(r#""username": "essai""#));
    // Typed instead: the keyring still holds the account for the next start.
    let credentials = typed("essai-mdp", None).map(|c| Credentials { remember: true, ..c });
    assert_eq!(core.servers.connect("n", credentials).unwrap().access, ServerAccess::Session);
    assert!(fs::read_to_string(&file).unwrap().contains(r#""username": "essai""#));
}

/// Waits in the folder `slow`, once the folder `seen` was listed.
struct Slow {
    inner: LocalVolume,
    seen: AtomicBool,
    released: AtomicBool,
}
impl Slow {
    fn until(flag: &AtomicBool) {
        let start = Instant::now();
        while !flag.load(Relaxed) {
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
impl Volume for Slow {
    fn list(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        let entries = self.inner.list(dir);
        match dir.as_str() {
            "seen" => self.seen.store(true, Relaxed),
            "slow" => Self::until(&self.released),
            _ => {}
        }
        entries
    }
    fn space(&self) -> Result<Space> {
        self.inner.space()
    }
    fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.inner.stat(path)
    }
    fn open_read(&self, file: &RelPath) -> Result<Box<dyn ReadStream>> {
        self.inner.open_read(file)
    }
    fn create_new(&self, file: &RelPath) -> Result<Box<dyn WriteStream>> {
        self.inner.create_new(file)
    }
    fn create_dir(&self, dir: &RelPath) -> Result<()> {
        self.inner.create_dir(dir)
    }
    fn rename(&self, from: &RelPath, to: &RelPath) -> Result<()> {
        self.inner.rename(from, to)
    }
    fn remove_file(&self, file: &RelPath) -> Result<()> {
        self.inner.remove_file(file)
    }
    fn remove_dir(&self, dir: &RelPath) -> Result<()> {
        self.inner.remove_dir(dir)
    }
    fn set_modified(&self, path: &RelPath, unix_ms: i64) -> Result<()> {
        self.inner.set_modified(path, unix_ms)
    }
    fn windows_names(&self) -> bool {
        false
    }
}

#[test]
fn scan_knows_what_changed_meanwhile() {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["slow", "seen/sub", "other"] {
        fs::create_dir_all(tmp.path().join(name)).unwrap();
        fs::write(tmp.path().join(name).join("f"), "x".repeat(10_000)).unwrap();
    }
    let home = tempfile::tempdir().unwrap();
    let core = new_core(home.path());
    let inner = LocalVolume::new(tmp.path());
    let volume = Arc::new(Slow { inner, seen: AtomicBool::new(false), released: AtomicBool::new(false) });
    lock(&core.local).insert("local:slow".into(), volume.clone());

    let scan = core.start_scan("local:slow").unwrap();
    Slow::until(&volume.seen);
    let deletion = core.start_delete(vec![at("local:slow", "seen/sub")], true).unwrap();
    assert_eq!(wait(&core, deletion).state, JobState::Done);
    core.rename(&at("local:slow", "other"), "renamed").unwrap();
    volume.released.store(true, Relaxed);
    assert_eq!(wait(&core, scan).state, JobState::Done);
    let folders = core.scan("local:slow").map(|s| read(&s.tree).children(&RelPath::root()).unwrap()).unwrap();
    assert_eq!(folders.keys().map(String::as_str).collect::<HashSet<_>>(), HashSet::from(["slow", "seen", "renamed"]));
    assert_eq!((folders["seen"].files, folders["renamed"].files), (0, 1));
}
