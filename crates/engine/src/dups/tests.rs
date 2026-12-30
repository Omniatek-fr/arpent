use super::*;
use crate::{
    ErrorCode, RelPath, Result, Task, Volume,
    fs::local::LocalVolume,
    scan::{ScanTree, scan},
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const DISK: &str = "local:/disk";

fn p(s: &str) -> RelPath {
    RelPath::parse(s).unwrap()
}
fn copy(path: &str) -> FileCopy {
    FileCopy { location: DISK.into(), path: path.into(), modified: None }
}
fn group(size: u64, paths: &[&str]) -> Group {
    Group { size, copies: paths.iter().map(|p| copy(p)).collect() }
}

struct Disk {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
}

impl Disk {
    fn new(files: &[(&str, &str)]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("disk");
        let disk = Self { home: tmp.path().join("home"), root, _tmp: tmp };
        fs::create_dir_all(&disk.root).unwrap();
        files.iter().for_each(|(path, text)| disk.write(path, text));
        disk
    }
    fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn has(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }
    fn volume(&self) -> Arc<dyn Volume> {
        Arc::new(LocalVolume::new(&self.root))
    }
    fn tree(&self) -> ScanTree {
        scan(&*self.volume(), &p(""), &[], 2, &Task::new()).unwrap()
    }
    fn found(&self) -> Vec<Group> {
        self.search(&HashCache::open(self.home.join("hashes"))).0
    }
    fn search(&self, cache: &HashCache) -> (Vec<Group>, u64) {
        self.search_in("", cache)
    }
    fn search_in(&self, folder: &str, cache: &HashCache) -> (Vec<Group>, u64) {
        let (volume, tree) = (self.volume(), self.tree());
        let folder = p(folder);
        let source = Source { location: DISK.into(), volume: &*volume, disk: "d".into(), tree: &tree, folder };
        let candidates = Candidates::new(&[source], Params { min_size: 1, across: false });
        let places = HashMap::from([(DISK.into(), Place { volume: volume.clone(), disk: "d".into() })]);
        let (groups, task) = (Mutex::new(Vec::new()), Task::new());
        search(&candidates, &places, cache, &task, &|g| groups.lock().unwrap().push(g)).unwrap();
        let mut groups = groups.into_inner().unwrap();
        groups.sort_by(|a, b| a.copies[0].path.cmp(&b.copies[0].path));
        (groups, task.progress().bytes_done)
    }
    fn set_aside(&self) -> SetAside {
        SetAside::open(self.home.join("aside"))
    }
    fn open(&self) -> impl Fn(&str) -> Result<Arc<dyn Volume>> + Sync {
        let volume = self.volume();
        move |_| Ok(volume.clone())
    }
    /// The dates are those of now.
    fn the_move(&self, remove: &str, keep: &str) -> Move {
        let at = |path: &str| {
            let e = self.volume().stat(&p(path)).unwrap();
            (e.size, FileCopy { modified: e.modified, ..copy(path) })
        };
        let ((size, remove), (_, keep)) = (at(remove), at(keep));
        Move { size, remove, keep }
    }
}

fn paths(g: &Group) -> Vec<&str> {
    g.copies.iter().map(|c| c.path.as_str()).collect()
}
fn reasons(out: &Outcome) -> Vec<ErrorCode> {
    assert!(out.error.is_none(), "{out:?}");
    out.report.skipped.iter().map(|s| s.reason.code).collect()
}

#[test]
fn only_equal_contents_are_grouped() {
    let long = |middle: &str| format!("{}{middle}{}", "a".repeat(200_000), "z".repeat(200_000));
    let d = Disk::new(&[
        ("one/big", &long("1")),
        ("two/big", &long("1")),
        ("two/same-ends", &long("2")),
        ("one/small", "abc"),
        ("small", "abc"),
        ("other", "abd"),
        ("empty1", ""),
        ("empty2", ""),
        ("Arpent-duplicates/x/small", "abc"),
        (".Trash-1000/files/small", "abc"),
    ]);
    #[cfg(unix)]
    {
        fs::hard_link(d.root.join("other"), d.root.join("other-name")).unwrap();
        std::os::unix::fs::symlink("small", d.root.join("link")).unwrap();
    }
    let cache = HashCache::open(d.home.join("hashes"));
    let (groups, read) = d.search(&cache);
    let found: Vec<_> = groups.iter().map(paths).collect();
    assert_eq!(found, [vec!["one/big", "two/big"], vec!["small", "one/small"]]);
    assert_eq!(read, 3 * 400_001);

    // Nothing is read twice, even by another process, unless it changed.
    let cache = HashCache::open(d.home.join("hashes"));
    assert_eq!(d.search(&cache), (groups, 0));
    let file = fs::File::options().write(true).open(d.root.join("two/big")).unwrap();
    file.set_modified(std::time::UNIX_EPOCH).unwrap();
    assert_eq!(d.search(&cache).1, 400_001);
}

#[test]
fn different_disks_are_compared_on_request_only() {
    let (one, two) = (Disk::new(&[("a", "abc")]), Disk::new(&[("b", "abc")]));
    let (v1, v2, t1, t2) = (one.volume(), two.volume(), one.tree(), two.tree());
    let sources = |disk: &str| {
        let source = |location: &str, volume, disk: &str, tree| Source {
            location: location.into(),
            volume,
            disk: disk.into(),
            tree,
            folder: p(""),
        };
        [source("1", &*v1, "x", &t1), source("2", &*v2, disk, &t2)]
    };
    let none = |disk, across| Candidates::new(&sources(disk), Params { min_size: 1, across }).is_empty();
    assert!(none("y", false));
    assert!(!none("y", true));
    assert!(!none("x", false));
    // A folder given twice.
    let [s, _] = sources("x");
    let [mut again, _] = sources("x");
    again.folder = p("a");
    assert!(Candidates::new(&[s, again], Params { min_size: 1, across: false }).is_empty());
}

#[test]
fn pairs_are_the_highest_folders_with_the_same_content() {
    let groups = [
        group(10, &["mine/photos/2019/a.jpg", "old/pc/photos/2019/a.jpg"]),
        group(20, &["mine/photos/2020/b.jpg", "old/pc/photos/2020/b.jpg"]),
        group(5, &["photos/c.jpg", "photos/c (1).jpg", "photos/c (2).jpg"]),
        group(1, &["d.txt", "x/d.txt"]),
    ];
    let pairs = pairs_of(&groups);
    let shown: Vec<_> = pairs.iter().map(|p| (p.a.path.as_str(), p.b.path.as_str(), p.files, p.bytes)).collect();
    assert_eq!(shown, [("mine/photos", "old/pc/photos", 2, 30), ("photos", "photos", 2, 10), ("", "x", 1, 1)]);
    assert_eq!(pairs[1].matches, [(2, 0, 1), (2, 0, 2)]);
    assert_eq!(pairs[2].matches, [(3, 0, 1)]);
}

/// Renamed or not, in one order or the other: one pair for two folders.
#[test]
fn two_folders_give_one_pair() {
    let groups = [
        group(10, &["a/photos/1.jpg", "a-b/photos/1.jpg"]),
        group(7, &["a/photos/2.jpg", "a-b/photos/IMG_2.jpg"]),
        group(3, &["a/photos/3.jpg", "a-b/photos/3.jpg", "a-b/photos/3 (1).jpg"]),
    ];
    let pairs = pairs_of(&groups);
    assert_eq!(pairs.len(), 2, "{pairs:#?}");
    let pair = &pairs[0];
    assert_eq!((pair.files, pair.bytes, pair.matches.len()), (3, 20, 4));
    for &(g, a, b) in &pair.matches {
        for (side, copy) in [(&pair.a, a), (&pair.b, b)] {
            let path = &groups[g as usize].copies[copy as usize].path;
            assert_eq!(path.rsplit_once('/').unwrap().0, side.path);
        }
    }
}

#[test]
fn many_files_of_one_size() {
    let files: Vec<(String, String)> = (0..300).map(|n| (format!("{n}"), format!("{:04}", n % 150))).collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect();
    let groups = Disk::new(&files).found();
    assert_eq!((groups.len(), groups.iter().map(|g| g.copies.len()).sum::<usize>()), (150, 300));
}

#[test]
fn what_is_aside_is_never_searched_nor_moved() {
    let d = Disk::new(&[("a", "abc"), ("Arpent-duplicates/s/a", "abc"), ("Arpent-duplicates/s/b", "abc")]);
    assert!(d.search_in("Arpent-duplicates/s", &HashCache::open(d.home.join("hashes"))).0.is_empty());
    let moves = [d.the_move("Arpent-duplicates/s/a", "a")];
    let out = d.set_aside().set_aside(&d.open(), &moves, 0, "t", &Task::new());
    assert_eq!(reasons(&out), [ErrorCode::Unsupported]);
}

#[test]
fn set_aside_then_put_back() {
    let d = Disk::new(&[("keep/a", "abc"), ("old/deep/a", "abc"), ("old/b", "abc")]);
    let (aside, open) = (d.set_aside(), d.open());
    let moves = [d.the_move("old/deep/a", "keep/a"), d.the_move("old/b", "keep/a")];
    let out = aside.set_aside(&open, &moves, 7, "now", &Task::new());
    assert_eq!((reasons(&out), out.report.files, out.moved.len()), (vec![], 2, 2));
    assert!(!d.has("old/b") && d.has("Arpent-duplicates/now/old/deep/a"));

    // Another file took the place of one of them.
    d.write("old/b", "new");
    fs::remove_dir(d.root.join("old/deep")).unwrap();
    // As after a restart.
    let aside = d.set_aside();
    let batch = aside.batches().remove(0);
    assert_eq!((batch.files, batch.bytes, batch.at, batch.folder.as_str()), (2, 6, 7, "Arpent-duplicates/now"));
    let out = aside.restore(&open, "now", &Task::new());
    assert_eq!((reasons(&out), out.report.files), (vec![ErrorCode::AlreadyExists], 1));
    assert!(d.has("old/deep/a") && fs::read(d.root.join("old/b")).unwrap() == b"new");
    assert_eq!(aside.files("now", 0, 9).unwrap(), [("old/b".to_owned(), 3)]);

    fs::remove_file(d.root.join("old/b")).unwrap();
    assert!(reasons(&aside.restore(&open, "now", &Task::new())).is_empty());
    assert!(d.has("old/b") && !d.has("Arpent-duplicates") && aside.batches().is_empty());
    assert_eq!(fs::read_dir(d.home.join("aside")).unwrap().count(), 0);
}

#[test]
fn a_copy_always_stays() {
    let d = Disk::new(&[("a", "abc"), ("b", "abc"), ("c", "abc"), ("e", "abc"), ("f", "abc"), ("g", "abc")]);
    let (aside, open) = (d.set_aside(), d.open());
    let run = |moves: &[Move]| reasons(&aside.set_aside(&open, moves, 0, "s", &Task::new()));
    // Each one relies on the other.
    let both = [d.the_move("a", "b"), d.the_move("b", "a")];
    assert_eq!(run(&both), [ErrorCode::Unsupported, ErrorCode::Unsupported]);
    assert_eq!(run(&[d.the_move("a", "a")]), [ErrorCode::Unsupported]);
    // Changed, or gone, since the search.
    let late = [d.the_move("e", "b"), d.the_move("c", "f"), d.the_move("a", "g")];
    d.write("e", "abcd");
    d.write("f", "abcd");
    fs::remove_file(d.root.join("g")).unwrap();
    assert_eq!(run(&late), [ErrorCode::FileChanged, ErrorCode::NoOtherCopy, ErrorCode::NoOtherCopy]);
    assert!(["a", "b", "c", "e", "f"].iter().all(|f| d.has(f)) && !d.has("Arpent-duplicates"));
}

/// Calls `before` ahead of each question, and does not tell the numbers of the files.
#[cfg(unix)]
struct Mute(LocalVolume, Before);
#[cfg(unix)]
type Before = Box<dyn Fn(&str, &RelPath) -> Result<()> + Send + Sync>;

#[cfg(unix)]
impl Volume for Mute {
    fn space(&self) -> Result<crate::Space> {
        self.0.space()
    }
    fn list(&self, dir: &RelPath) -> Result<Vec<crate::Entry>> {
        self.0.list(dir)
    }
    fn stat(&self, path: &RelPath) -> Result<crate::Entry> {
        self.1("stat", path)?;
        self.0.stat(path)
    }
    fn open_read(&self, file: &RelPath) -> Result<Box<dyn crate::ReadStream>> {
        self.1("open_read", file)?;
        self.0.open_read(file)
    }
    fn create_new(&self, file: &RelPath) -> Result<Box<dyn crate::WriteStream>> {
        self.0.create_new(file)
    }
    fn create_dir(&self, dir: &RelPath) -> Result<()> {
        self.0.create_dir(dir)
    }
    fn rename(&self, from: &RelPath, to: &RelPath) -> Result<()> {
        self.1("rename", from)?;
        self.0.rename(from, to)
    }
    fn remove_file(&self, file: &RelPath) -> Result<()> {
        self.1("remove_file", file)?;
        self.0.remove_file(file)
    }
    fn remove_dir(&self, dir: &RelPath) -> Result<()> {
        self.0.remove_dir(dir)
    }
    fn set_modified(&self, path: &RelPath, unix_ms: i64) -> Result<()> {
        self.0.set_modified(path, unix_ms)
    }
    fn windows_names(&self) -> bool {
        false
    }
}

/// Two volumes on one folder, that do not tell the numbers of their files.
#[cfg(unix)]
#[test]
fn one_file_seen_by_two_ways_is_put_back() {
    let d = Disk::new(&[("sub/a", "abc")]);
    let modified = d.volume().stat(&p("sub/a")).unwrap().modified;
    let seen = |location: &str, path: &str| FileCopy { location: location.into(), path: path.into(), modified };
    let the_move = Move { size: 3, remove: seen("whole", "sub/a"), keep: seen("part", "a") };
    let place = |root: &Path| -> Arc<dyn Volume> { Arc::new(Mute(LocalVolume::new(root), Box::new(|_, _| Ok(())))) };
    let mute = |l: &str| Ok(place(&if l == "whole" { d.root.clone() } else { d.root.join("sub") }));
    let telling = |l: &str| {
        let root = if l == "whole" { d.root.clone() } else { d.root.join("sub") };
        Ok(Arc::new(LocalVolume::new(root)) as Arc<dyn Volume>)
    };
    for open in [&mute as Open, &telling] {
        let out = d.set_aside().set_aside(open, std::slice::from_ref(&the_move), 0, "s", &Task::new());
        assert_eq!(reasons(&out), [ErrorCode::SameFile]);
        assert!(d.has("sub/a") && !d.has("Arpent-duplicates") && d.set_aside().batches().is_empty());
    }
}

#[test]
fn emptying_compares_with_the_kept_copy() {
    let files = ["a", "b", "c", "e"].map(|n| [(format!("keep/{n}"), "abc"), (format!("old/{n}"), "abc")]);
    let files: Vec<(&str, &str)> = files.iter().flatten().map(|(p, t)| (p.as_str(), *t)).collect();
    let d = Disk::new(&files);
    let (aside, open) = (d.set_aside(), d.open());
    let moves = ["a", "b", "c", "e"].map(|n| d.the_move(&format!("old/{n}"), &format!("keep/{n}")));
    aside.set_aside(&open, &moves, 0, "s", &Task::new());
    // The kept copies: one is the same, one has another content, one is gone, and the last one
    // was set aside in favour of a third copy.
    d.write("keep/b", "xyz");
    fs::remove_file(d.root.join("keep/c")).unwrap();
    d.write("third", "abc");
    aside.set_aside(&open, &[d.the_move("keep/e", "third")], 0, "t", &Task::new());

    let out = aside.empty(&open, "s", &Task::new());
    assert_eq!((reasons(&out), out.report.bytes), (vec![ErrorCode::NoOtherCopy; 2], 6));
    let left = aside.files("s", 0, 9).unwrap();
    assert_eq!(left, [("old/b".to_owned(), 3), ("old/c".to_owned(), 3)]);
    assert!(d.has("Arpent-duplicates/s/old/b") && !d.has("Arpent-duplicates/s/old/a"));
    assert!(reasons(&aside.empty(&open, "t", &Task::new())).is_empty());
    assert!(d.has("third"));
}

#[test]
fn a_missing_disk_is_not_a_missing_file() {
    let d = Disk::new(&[("a", "abc"), ("b", "abc")]);
    let (aside, open) = (d.set_aside(), d.open());
    aside.set_aside(&open, &[d.the_move("b", "a")], 0, "s", &Task::new());
    fs::rename(d.root.join("Arpent-duplicates"), d.home.join("away")).unwrap();
    for out in [aside.empty(&open, "s", &Task::new()), aside.restore(&open, "s", &Task::new())] {
        assert_eq!(out.error.unwrap().code, ErrorCode::NotFound);
    }
    assert_eq!(aside.batches().len(), 1);
    aside.forget("s").unwrap();
    assert!(d.set_aside().batches().is_empty() && d.home.join("away/s/b").exists());
}

/// Written before the moves: a power cut leaves files that were announced and never moved.
#[test]
fn a_journal_cut_short_is_still_read() {
    let d = Disk::new(&[("a", "abc"), ("b", "abc"), ("c", "abc")]);
    let (aside, open) = (d.set_aside(), d.open());
    aside.set_aside(&open, &[d.the_move("b", "a"), d.the_move("c", "a")], 0, "s", &Task::new());
    fs::rename(d.root.join("Arpent-duplicates/s/c"), d.root.join("c")).unwrap();
    let file = d.home.join("aside/s.jsonl");
    let mut text = fs::read(&file).unwrap();
    text.extend_from_slice(b"{\"gone\":");
    fs::write(&file, text).unwrap();

    let aside = d.set_aside();
    let out = aside.restore(&open, "s", &Task::new());
    assert_eq!((reasons(&out), out.report.files), (vec![], 1));
    assert!(d.has("b") && d.has("c") && d.found()[0].copies.len() == 3);
}

/// The root of a disk rarely belongs to its user.
#[cfg(unix)]
#[test]
fn the_folder_is_made_where_it_can_be() {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: always succeeds.
    if unsafe { libc::getuid() } == 0 {
        return;
    }
    let d = Disk::new(&[("home/me/a", "abc"), ("home/me/x/b", "abc")]);
    let rights = |mode| {
        for dir in ["", "home"] {
            fs::set_permissions(d.root.join(dir), fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    let the_move = d.the_move("home/me/x/b", "home/me/a");
    rights(0o500);
    let out = d.set_aside().set_aside(&d.open(), &[the_move], 0, "s", &Task::new());
    rights(0o700);
    assert!(reasons(&out).is_empty());
    assert!(d.has("home/me/Arpent-duplicates/s/x/b"));
}

/// A disk that disappears in the middle looks like a disk whose files were all deleted.
#[cfg(unix)]
#[test]
fn an_unplugged_disk_loses_nothing() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    let names: Vec<String> = (0..6).map(|n| format!("old/{n}")).collect();
    for operation in ["set aside", "restore", "empty"] {
        let mut files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "abc")).collect();
        files.push(("keep", "abc"));
        let d = Disk::new(&files);
        let aside = d.set_aside();
        let moves: Vec<Move> = names.iter().map(|n| d.the_move(n, "keep")).collect();
        if operation != "set aside" {
            aside.set_aside(&d.open(), &moves, 0, "s", &Task::new());
        }
        let (root, away) = (d.root.clone(), d.home.join("away"));
        let left = AtomicU32::new(3);
        let unplug = move |call: &str, _: &RelPath| {
            let is_last = call == if operation == "empty" { "remove_file" } else { "rename" };
            if is_last && left.fetch_sub(1, Relaxed) == 1 {
                fs::rename(&root, &away).unwrap();
            }
            Ok(())
        };
        let volume: Arc<dyn Volume> = Arc::new(Mute(LocalVolume::new(&d.root), Box::new(unplug)));
        let open = |_: &str| Ok(volume.clone());
        let out = match operation {
            "set aside" => aside.set_aside(&open, &moves, 0, "s", &Task::new()),
            "restore" => aside.restore(&open, "s", &Task::new()),
            _ => aside.empty(&open, "s", &Task::new()),
        };
        assert!(out.error.is_some(), "{operation}: {out:?}");
        fs::rename(d.home.join("away"), &d.root).unwrap();
        let known: Vec<String> = aside.files("s", 0, 9).unwrap().into_iter().map(|(path, _)| path).collect();
        for name in &names {
            let is_aside = d.has(&format!("Arpent-duplicates/s/{name}"));
            assert!(!is_aside || known.contains(name), "{operation}: {name} is forgotten");
        }
        assert!(aside.restore(&d.open(), "s", &Task::new()).error.is_none());
        assert_eq!(names.iter().filter(|n| d.has(n)).count(), if operation == "empty" { 4 } else { 6 });
    }
}

#[test]
fn a_stop_leaves_an_exact_journal() {
    let d = Disk::new(&[("a", "abc"), ("b", "abc"), ("c", "abc")]);
    let (aside, moves) = (d.set_aside(), [d.the_move("b", "a"), d.the_move("c", "a")]);
    let refused = |_: &str| Err(crate::Error::new(ErrorCode::AuthRequired, "test"));
    let there = d.open();
    let calls = std::sync::atomic::AtomicU32::new(0);
    // The first call is for the files to move, the others for the copy that stays.
    let open =
        |l: &str| if calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 { there(l) } else { refused(l) };
    assert_eq!(reasons(&aside.set_aside(&open, &moves, 0, "s", &Task::new())), [ErrorCode::AuthRequired; 2]);
    assert!(aside.batches().is_empty() && !d.has("Arpent-duplicates"));
    let task = Task::new();
    let open = |l: &str| {
        if calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 4 {
            task.cancel();
        }
        there(l)
    };
    assert_eq!(aside.set_aside(&open, &moves, 0, "s", &task).error.unwrap().code, ErrorCode::Cancelled);
    assert_eq!(aside.batches().first().map_or(0, |b| b.files), 1);
}

#[cfg(unix)]
#[test]
fn a_file_found_missing_does_not_end_the_search_as_complete() {
    let d = Disk::new(&[("a", "abc"), ("b", "abc")]);
    let (volume, tree) = (d.volume(), d.tree());
    let source = Source { location: DISK.into(), volume: &*volume, disk: "d".into(), tree: &tree, folder: p("") };
    let candidates = Candidates::new(&[source], Params { min_size: 1, across: false });
    let places = HashMap::from([(DISK.into(), Place { volume: volume.clone(), disk: "d".into() })]);
    let run = || search(&candidates, &places, &HashCache::open(d.home.join("h")), &Task::new(), &|_| ());
    fs::remove_file(d.root.join("a")).unwrap();
    assert_eq!(run().unwrap().groups, 0);
    // An empty mount point.
    fs::remove_file(d.root.join("b")).unwrap();
    assert_eq!(run().unwrap_err().code, ErrorCode::Unreachable);
}
