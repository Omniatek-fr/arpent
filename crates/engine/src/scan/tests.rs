use super::*;
use crate::{Entry, ReadStream, Space, WriteStream};
use std::{fs, time::Instant};

fn p(s: &str) -> RelPath {
    RelPath::parse(s).unwrap()
}

/// A read-only volume whose listings come from a function.
struct Fake<F>(F);

impl<F: Fn(&str) -> Result<Vec<Entry>> + Send + Sync> Volume for Fake<F> {
    fn list(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        (self.0)(dir.as_str())
    }
    fn stat(&self, path: &RelPath) -> Result<Entry> {
        let siblings = self.list(&path.parent().unwrap())?;
        let found = siblings.into_iter().find(|e| Some(e.name.as_str()) == path.file_name());
        found.ok_or_else(|| Error::new(ErrorCode::NotFound, "gone"))
    }
    fn space(&self) -> Result<Space> {
        unreachable!()
    }
    fn open_read(&self, _: &RelPath) -> Result<Box<dyn ReadStream>> {
        unreachable!()
    }
    fn create_new(&self, _: &RelPath) -> Result<Box<dyn WriteStream>> {
        unreachable!()
    }
    fn create_dir(&self, _: &RelPath) -> Result<()> {
        unreachable!()
    }
    fn rename(&self, _: &RelPath, _: &RelPath) -> Result<()> {
        unreachable!()
    }
    fn remove_file(&self, _: &RelPath) -> Result<()> {
        unreachable!()
    }
    fn remove_dir(&self, _: &RelPath) -> Result<()> {
        unreachable!()
    }
    fn set_modified(&self, _: &RelPath, _: i64) -> Result<()> {
        unreachable!()
    }
    fn windows_names(&self) -> bool {
        false
    }
}

fn entry(name: impl Into<String>, kind: EntryKind, size: u64) -> Entry {
    let hidden = false;
    let modified = Some(1_700_000_000_000 + size as i64);
    Entry { name: name.into(), kind, size, on_disk: size, modified, hidden, addressable: true, hard_link: None }
}
fn file(name: impl Into<String>, size: u64) -> Entry {
    entry(name, EntryKind::File, size)
}
fn dir(name: impl Into<String>) -> Entry {
    entry(name, EntryKind::Dir, 0)
}

fn sample(path: &str) -> Result<Vec<Entry>> {
    Ok(match path {
        "" => vec![dir("films"), dir("work"), dir("private"), dir("other-disk"), file("note.txt", 100)],
        "films" => vec![file("a.mkv", 5_000), file("b.mp4", 3_000), dir("old")],
        "films/old" => vec![file("c.avi", 1_000), Entry { hard_link: Some((1, 7)), ..file("link.avi", 400) }],
        "work" => vec![file("report.docx", 700), Entry { hard_link: Some((1, 7)), ..file("link.avi", 400) }],
        "private" => return Err(Error::new(ErrorCode::AccessDenied, "no")),
        "other-disk" => panic!("excluded"),
        _ => return Err(Error::new(ErrorCode::NotFound, "?")),
    })
}

fn scanned() -> ScanTree {
    scan(&Fake(sample), &RelPath::root(), &[p("other-disk")], 4, &Task::new()).unwrap()
}

/// Everything the queries can tell, to compare two trees.
fn content(t: &ScanTree) -> impl PartialEq + std::fmt::Debug + use<> {
    let folders = ["", "films", "films/old", "work"].map(|d| t.children(&p(d)));
    (t.info(), folders, t.top_files(&p(""), 100), t.by_category(&p("")), t.contents(&p("")))
}

#[test]
fn unreadable_folder_is_counted_and_passed_over() {
    let task = Task::new();
    let t = scan(&Fake(sample), &RelPath::root(), &[p("other-disk")], 4, &task).unwrap();
    let i = t.info();
    assert_eq!((i.files, i.dirs, i.bytes, i.unreadable), (7, 5, 10_200, 1));
    assert_eq!((task.progress().files_done, task.progress().bytes_done), (7, 10_200));
    assert_eq!(t.skipped()[0].path, "private");
    let children = t.children(&p("")).unwrap();
    assert!(children.contains_key("work") && !children.contains_key("private") && !children.contains_key("other-disk"));
    assert_eq!(t.top_files(&p("films"), 2)[1].path, "films/b.mp4");
    assert_eq!(t.by_category(&p(""))[0].category, Category::Video);

    let gone = |path: &str| match path {
        "work" => Err(Error::new(ErrorCode::Unreachable, "off")),
        _ => sample(path),
    };
    let e = scan(&Fake(gone), &RelPath::root(), &[p("other-disk")], 4, &Task::new()).unwrap_err();
    assert_eq!(e.code, ErrorCode::Unreachable);
    let stop = Task::new();
    let cancels = |path: &str| {
        stop.cancel();
        sample(path)
    };
    let e = scan(&Fake(cancels), &RelPath::root(), &[], 1, &stop).unwrap_err();
    assert_eq!(e.code, ErrorCode::Cancelled);
}

#[cfg(unix)]
#[test]
fn hard_link_counts_once_on_a_real_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let at = |s: &str| tmp.path().join(s);
    fs::create_dir_all(at("a/b")).unwrap();
    fs::create_dir(at("c")).unwrap();
    fs::write(at("a/b/one"), vec![1; 8192]).unwrap();
    fs::write(at("c/two"), vec![1; 4096]).unwrap();
    fs::hard_link(at("a/b/one"), at("c/same")).unwrap();
    std::os::unix::fs::symlink("..", at("c/loop")).unwrap();
    let vol = crate::fs::local::LocalVolume::new(tmp.path());
    let mut t = scan(&vol, &RelPath::root(), &[], 4, &Task::new()).unwrap();
    let i = t.info();
    assert_eq!((i.files, i.dirs, i.bytes), (3, 3, 12_288));

    // Whichever name was counted, deleting one leaves the space used.
    fs::remove_dir_all(at("a")).unwrap();
    assert!(t.remove(&p("a")));
    assert_eq!((t.info().files, t.info().dirs, t.info().bytes), (2, 1, 12_288));
}

#[test]
fn changes_update_ancestors() {
    let mut t = scanned();
    // The other name of the hard link takes over its 400 bytes.
    assert!(t.remove(&p("films/old")));
    assert_eq!(t.lookup(&p("films")), Some(Totals { bytes: 8_000, files: 2, dirs: 0 }));
    assert_eq!(t.lookup(&p("work")).unwrap().bytes, 1_100);
    assert_eq!((t.info().bytes, t.info().files, t.info().dirs), (9_200, 5, 4));
    assert!(t.lookup(&p("films/old/c.avi")).is_none());
    assert!(!t.remove(&p("films/old")));

    // Back again, as a new folder, then as a known one.
    for _ in 0..2 {
        t.rescan(&Fake(sample), &p("films/old"), 2, &Task::new()).unwrap();
        assert_eq!((t.info().bytes, t.info().files, t.info().dirs), (10_200, 7, 5));
    }
    assert!(t.rename(&p("films"), &p("work/movies")));
    assert_eq!(t.lookup(&p("work")), Some(Totals { bytes: 10_100, files: 6, dirs: 2 }));
    assert_eq!(t.top_files(&p(""), 1)[0].path, "work/movies/a.mkv");
    assert_eq!((t.info().bytes, t.info().files, t.info().dirs), (10_200, 7, 5));
    assert!(!t.rename(&p("work"), &p("work/movies/x")));

    t.rescan(&Fake(|_: &str| Ok(vec![])), &p("private"), 1, &Task::new()).unwrap();
    assert_eq!((t.info().unreadable, t.info().dirs), (0, 4), "gone from the storage: forgotten");
}

#[test]
fn renumbering_keeps_the_content() {
    let big = |path: &str| match path {
        "" => Ok(vec![dir("big"), dir("films"), dir("work"), dir("private")]),
        "big" => Ok((0..20_000).map(|i| file(format!("{i}.txt"), 10)).collect()),
        _ => sample(path),
    };
    let mut t = scan(&Fake(big), &RelPath::root(), &[], 4, &Task::new()).unwrap();
    assert!(t.remove(&p("big")));
    assert!(t.nodes.len() < 20 && t.garbage == 0);
    let i = t.info();
    assert_eq!((i.files, i.dirs, i.bytes), (6, 4, 10_100));
    assert!(t.remove(&p("films")));
    assert_eq!(t.lookup(&p("work")).unwrap().bytes, 1_100);
}

#[test]
fn contents_by_size() {
    let v = Fake(|path: &str| {
        Ok(match path {
            "" => {
                let small = (0..1200).map(|i| file(format!("f{i:04}"), 10));
                small.chain([dir("films"), dir("empty"), file("big.zip", 5000)]).collect()
            }
            "films" => (0..30).map(|i| file(format!("{i:02}.mkv"), 100 + i)).chain([file("notes.txt", 1)]).collect(),
            _ => Vec::new(),
        })
    });
    let t = scan(&v, &p(""), &[], 2, &Task::new()).unwrap();
    let c = t.contents(&p("")).unwrap();
    assert_eq!((c.shelves.len(), c.bytes), (1001, t.info().bytes));
    assert_eq!(c.shelves.iter().map(|s| s.item.size).sum::<u64>(), c.bytes);
    let films = &c.shelves[1];
    assert_eq!((c.shelves[0].item.name.as_str(), films.item.name.as_str()), ("big.zip", "films"));
    assert_eq!((films.item.category, films.files, films.parts.len()), (Category::Video, 31, 25));
    assert_eq!(films.parts.iter().map(|p| p.size).sum::<u64>(), films.item.size);
    let rest = &c.shelves[1000];
    assert!(rest.item.grouped && rest.files == 1203 - 1000, "{rest:?}");
    assert!(t.contents(&p("big.zip")).is_none() && t.contents(&p("nowhere")).is_none());
}

#[test]
fn saved_and_read_back_or_refused() {
    let t = scanned();
    let mut saved = Vec::new();
    t.save(&mut saved).unwrap();
    let mut back = ScanTree::load(&saved[..]).unwrap();
    assert_eq!(content(&back), content(&t));
    back.remove(&p("films/old"));
    assert_eq!(back.info().bytes, 9_200, "hard links are saved too");

    for len in 0..saved.len() {
        assert!(ScanTree::load(&saved[..len]).is_err(), "cut at {len}");
    }
    // A few bits of gzip carry no data: whatever is accepted must be the same scan.
    let expected = content(&t);
    for at in 0..saved.len() {
        let mut bad = saved.clone();
        bad[at] ^= 0x10;
        if let Ok(back) = ScanTree::load(&bad[..]) {
            assert!(at >= 9 && content(&back) == expected, "changed at {at}");
        }
    }
    // A valid stream that announces far more than it holds.
    let mut lie = saved[..9].to_vec();
    let mut gz = flate2::write::GzEncoder::new(&mut lie, flate2::Compression::fast());
    std::io::Write::write_all(&mut gz, &[0, 0, 0, 0x10, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F]).unwrap();
    gz.finish().unwrap();
    assert!(ScanTree::load(&lie[..]).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn mount_points_under_the_root() {
    let table = b"22 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
        23 22 0:5 / /proc rw - proc proc rw\n\
        24 22 8:2 / /home/My\\040disk rw - ext4 /dev/sdb1 rw\n\
        25 22 8:3 / /home2 rw - ext4 /dev/sdc1 rw\n";
    let under = |root: &str| walk::mounts_under(table, std::path::Path::new(root));
    assert_eq!(under("/"), [p("home/My disk"), p("home2"), p("proc")]);
    assert_eq!(under("/home"), [p("My disk")]);
}

/// `cargo test --release -p arpent-engine --lib two_million -- --ignored --nocapture`
#[test]
#[ignore = "measurement"]
fn two_million_files() {
    const EXT: [&str; 8] = ["jpg", "docx", "mkv", "rs", "zip", "dat", "pdf", "mp3"];
    let vol = Fake(|path: &str| {
        let depth = if path.is_empty() { 0 } else { path.split('/').count() };
        let seed = path.bytes().fold(7u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3));
        let files = |n: u64| {
            (0..n).map(move |i| {
                let r = (seed ^ i).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                let size = (r >> 40) * if r & 0xFF == 0 { 2_000 } else { 1 };
                Entry {
                    modified: Some(1_500_000_000_000 + (r >> 26) as i64),
                    ..file(format!("document number {i:05}.{}", EXT[(r >> 8) as usize % 8]), size)
                }
            })
        };
        Ok(match (depth, path) {
            (0, _) => (0..19).map(|i| dir(format!("share {i:02}"))).chain([dir("flat")]).collect(),
            (1, "flat") => files(200_000).collect(),
            (1, _) => (0..50).map(|i| dir(format!("project {i:03}"))).collect(),
            (2, _) => (0..20).map(|i| dir(format!("folder {i:02}"))).collect(),
            _ => files(95).collect(),
        })
    });
    let rss = || {
        let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
        let line = status.lines().find(|l| l.starts_with("VmRSS")).unwrap_or_default().to_owned();
        line.split_whitespace().nth(1).and_then(|n| n.parse::<u64>().ok()).unwrap_or_default() / 1024
    };
    fn time<T>(what: &str, f: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let out = f();
        println!("{what}: {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
        out
    }
    println!("node: {} bytes, RSS before: {} MB", size_of::<Node>(), rss());
    time("listings alone, 1 thread", || {
        let mut open = vec![RelPath::root()];
        while let Some(d) = open.pop() {
            for e in vol.list(&d).unwrap() {
                if e.kind == EntryKind::Dir {
                    open.push(d.join(&e.name).unwrap());
                }
            }
        }
    });
    let before = rss();
    let t = time("scan, 1 thread", || scan(&vol, &p(""), &[], 1, &Task::new()).unwrap());
    println!("{:?}, RSS added: {} MB, names: {} MB", t.info(), rss() - before, t.names.len() >> 20);
    drop(t);
    let mut t = time("scan, 8 threads", || scan(&vol, &p(""), &[], 8, &Task::new()).unwrap());
    time("contents of the root", || t.contents(&p("")));
    time("contents of 200000 files", || t.contents(&p("flat")));
    time("children of the root", || t.children(&p("")));
    time("children of 200000 files", || t.children(&p("flat")));
    time("lookup in 200000 files", || t.lookup(&p("flat/document number 00000.jpg")));
    time("top 100 files", || t.top_files(&p(""), 100));
    time("categories", || t.by_category(&p("")));
    let mut saved = Vec::new();
    time("save", || t.save(&mut saved).unwrap());
    println!("saved: {:.1} MB", saved.len() as f64 / 1e6);
    let back = time("load", || ScanTree::load(&saved[..]).unwrap());
    assert_eq!(back.info(), t.info());
    time("rescan of one file", || t.rescan(&vol, &p("share 01/project 001/folder 01"), 8, &Task::new()).unwrap());
    time("remove of 200000 files", || t.remove(&p("flat")));
    for i in 0..10 {
        t.remove(&p(&format!("share {i:02}")));
    }
    assert!(t.garbage < t.nodes.len());
}

/// Same result as a new scan, whatever changed in the folder.
#[test]
fn files_of_a_folder_follow_its_listing() {
    let linked = |name: &str| Entry { hard_link: Some((1, 9)), ..file(name, 40) };
    let before = |path: &str| match path {
        "" => Ok(vec![dir("d"), linked("other-name")]),
        "d" => Ok(vec![file("same", 1), file("bigger", 2), file("gone", 4), dir("sub"), linked("link")]),
        _ => Ok(vec![file("deep", 100)]),
    };
    let after = |path: &str| match path {
        "" => before(path),
        "d" => Ok(vec![linked("link"), dir("sub"), file("bigger", 20), file("new", 8), file("same", 1)]),
        _ => before(path),
    };
    let whole = |list: &dyn Fn(&str) -> Result<Vec<Entry>>| {
        // One thread: the name of a linked file that counts depends on the order.
        let list = |path: &str| list(path);
        let entries: HashMap<&str, Vec<Entry>> = ["", "d", "d/sub"].map(|p| (p, list(p).unwrap())).into();
        scan(&Fake(move |path: &str| Ok(entries[path].clone())), &p(""), &[], 1, &Task::new()).unwrap()
    };
    let mut tree = whole(&before);
    tree.update_files(&p("d"), &after("d").unwrap()).unwrap();
    let new = whole(&after);
    assert_eq!(tree.names(&p("d")), new.names(&p("d")));
    assert_eq!((tree.lookup(&p("d")), tree.lookup(&p(""))), (new.lookup(&p("d")), new.lookup(&p(""))));
    assert_eq!(tree.top_files(&p(""), 9), new.top_files(&p(""), 9));
}
