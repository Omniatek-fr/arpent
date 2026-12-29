//! The whole path of a user, on a throwaway Samba server.
use super::*;
use crate::{jobs::JobState, servers::Credentials};
use std::{path::Path, process::Command, time::Instant};

const PORT: &str = "14470";

struct Samba(tempfile::TempDir);
impl Samba {
    fn run(&self, action: &str) {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/samba-essai.sh");
        assert!(Command::new(script).arg(action).arg(self.0.path()).arg(PORT).status().unwrap().success());
    }
}
impl Drop for Samba {
    fn drop(&mut self) {
        self.run("stop");
    }
}

fn new_core(home: &Path) -> Arc<Core> {
    let folders = Folders { data: home.join("data"), cache: home.join("cache") };
    Core::new(Store::open(home.join("config")), folders, |_| {}, |_| {}, |_| Ok(()))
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

#[test]
fn from_login_to_deleted_source() {
    if !Command::new("smbd").arg("--version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("skipped: smbd is not installed");
        return;
    }
    let samba = Samba(tempfile::tempdir().unwrap());
    samba.run("start");
    let share = samba.0.path().join("prive");
    fs::create_dir_all(share.join("photos/été")).unwrap();
    fs::write(share.join("photos/été/a.txt"), "a".repeat(100_000)).unwrap();
    fs::write(share.join("photos/b.txt"), "b".repeat(50_000)).unwrap();
    // The same folder seen through another share.
    std::fs::write(samba.0.path().join("invite/free.txt"), "x").unwrap();

    let home = tempfile::tempdir().unwrap();
    let core = new_core(home.path());
    let server = core.servers.add(&format!("127.0.0.1:{PORT}")).unwrap();
    assert_eq!(server.shares.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["invite", "lecture", "prive"]);
    let groups: HashSet<_> = server.shares.iter().filter_map(|s| s.space.and(s.space_group.clone())).collect();
    assert_eq!(groups.len(), 1, "one disk: {:?}", server.shares);

    let typed = |password: &str| {
        Some(Credentials { username: "essai".into(), password: password.into(), remember: false, address: None })
    };
    assert_eq!(core.servers.connect(&server.id, typed("wrong")).unwrap_err().code, ErrorCode::BadCredentials);
    let server = core.servers.connect(&server.id, typed("essai-mdp")).unwrap();
    let place = server.shares.iter().find(|s| s.label == "prive").unwrap().id.clone();

    let job = wait(&core, core.start_scan(&place).unwrap());
    assert_eq!(job.state, JobState::Done, "{job:?}");
    let listed = core.list(&at(&place, "")).unwrap();
    assert_eq!(listed.iter().find(|e| e.entry.name == "photos").unwrap().total, Some(150_000));

    // Refused once the folder changed, then accepted on a new archive.
    let first = wait(&core, core.start_archive(at(&place, "photos"), "one.zip".into(), ArchiveFormat::Zip).unwrap());
    assert!(first.archive.as_ref().unwrap().can_delete_source, "{first:?}");
    fs::write(share.join("photos/new.txt"), "new").unwrap();
    let refused = wait(&core, core.delete_archive_source(first.id).unwrap());
    assert_eq!(refused.error.unwrap().code, ErrorCode::SourceChanged);
    assert!(share.join("photos/b.txt").exists());

    let second = wait(&core, core.start_archive(at(&place, "photos"), "two.7z".into(), ArchiveFormat::SevenZ).unwrap());
    let deleted = wait(&core, core.delete_archive_source(second.id).unwrap());
    assert_eq!(deleted.state, JobState::Done, "{deleted:?}");
    assert!(!share.join("photos").exists() && share.join("two.7z").exists());
    assert!(core.delete_archive_source(second.id).is_err());

    // The scan followed, and a new start finds it again, with the server off.
    let bytes = fs::metadata(share.join("one.zip")).unwrap().len() + fs::metadata(share.join("two.7z")).unwrap().len();
    assert_eq!(core.scan_info(&place).unwrap().info.bytes, bytes);
    core.close();
    drop(core);
    let saved = fs::read_to_string(home.path().join("config/settings.json")).unwrap();
    assert!(!saved.contains("essai-mdp"));
    samba.run("stop");
    let core = new_core(home.path());
    assert_eq!(core.scan_info(&place).unwrap().info.bytes, bytes);
    assert_eq!(core.servers.list()[0].shares.len(), 3);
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
    let ask = |sources: &[RelPath], to: &str| refuse_same_folder(&whole, sources, &inside, &p(to), &Task::new());
    assert_eq!(ask(&[p("a/f")], "").unwrap_err().code, ErrorCode::IntoItself);
    assert_eq!(ask(&[p("a")], "sub").unwrap_err().code, ErrorCode::IntoItself);
    assert!(ask(&[p("a/f")], "sub").is_ok());
    assert_eq!(fs::read_dir(tmp.path().join("a")).unwrap().count(), 2);
}
