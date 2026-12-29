//! What the interface can ask, without anything of Tauri: the commands only forward.
use crate::{
    jobs::{ArchiveResult, Job, JobKind, Jobs, Output},
    servers::{Servers, same_disk, unknown},
};
use arpent_engine::{
    Entry, EntryKind, Error, ErrorCode, Location, LocationKind, RelPath, Result, Target, Task, Volume,
    archive::{self, ArchiveFormat, ArchivePlan},
    credentials::CredentialStore,
    locations,
    ops::{self, Conflict, DeleteMode, TransferCheck},
    path::check_new_name,
    scan::{self, Category, CategoryStat, FileHit, ScanInfo, ScanTree, Tile},
    settings::Store,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    fs,
    hash::{Hash, Hasher},
    io::{Read, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

/// `Entry` in `api.ts`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedEntry {
    #[serde(flatten)]
    entry: Entry,
    total: Option<u64>,
    files: Option<u64>,
}

/// `ScanInfo` in `api.ts`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocatedScanInfo {
    location: String,
    #[serde(flatten)]
    info: ScanInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferKind {
    Copy,
    Move,
}

pub struct Folders {
    /// Scans and the last known shares.
    pub data: PathBuf,
    /// Files of the shares that were opened. Emptied at each start.
    pub cache: PathBuf,
}

struct Scan {
    tree: RwLock<ScanTree>,
    /// Changed since it was saved.
    dirty: AtomicBool,
}

pub struct Core {
    pub servers: Servers,
    pub jobs: Jobs,
    folders: Folders,
    local: Mutex<HashMap<String, Arc<dyn Volume>>>,
    /// `None`: there is no saved scan either.
    scans: Mutex<HashMap<String, Option<Arc<Scan>>>>,
    open_path: Box<dyn Fn(PathBuf) -> Result<()> + Send + Sync>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Core {
    pub fn new(
        settings: Store,
        folders: Folders,
        on_job: impl Fn(&Job) + Send + Sync + 'static,
        on_servers: impl Fn(Vec<crate::servers::Server>) + Send + Sync + 'static,
        open_path: impl Fn(PathBuf) -> Result<()> + Send + Sync + 'static,
    ) -> Arc<Self> {
        for folder in [folders.data.join("scans"), folders.cache.join("open")] {
            if folder.ends_with("open") {
                let _ = fs::remove_dir_all(&folder);
            }
            if let Err(e) = fs::create_dir_all(&folder) {
                log::error!("{}: {e}", folder.display());
            }
        }
        let shares_file = folders.data.join("shares.json");
        let core = Arc::new(Self {
            servers: Servers::new(settings, CredentialStore::new("Arpent"), shares_file, on_servers),
            jobs: Jobs::new(on_job),
            folders,
            local: Mutex::default(),
            scans: Mutex::default(),
            open_path: Box::new(open_path),
        });
        let weak = Arc::downgrade(&core);
        std::thread::spawn(move || {
            while let Some(core) = weak.upgrade() {
                core.save_scans();
                drop(core);
                std::thread::sleep(Duration::from_secs(5));
            }
        });
        core
    }

    /// Before the application closes.
    pub fn close(&self) {
        self.jobs.stop_all(Duration::from_secs(10));
        self.save_scans();
    }

    fn volume(&self, location: &str) -> Result<Arc<dyn Volume>> {
        if !location.starts_with("local:") {
            return self.servers.volume(location);
        }
        if let Some(v) = lock(&self.local).get(location) {
            return Ok(v.clone());
        }
        let volume: Arc<dyn Volume> = Arc::new(locations::open_local(location)?);
        lock(&self.local).insert(location.to_owned(), volume.clone());
        Ok(volume)
    }

    // --- Places ---

    pub fn local_locations(&self) -> Vec<Location> {
        let mut found = locations::local_locations();
        // A disk that was unplugged must not be reached through its old mount point.
        lock(&self.local).retain(|id, _| found.iter().any(|l| l.id == *id));
        // A share that the system mounted and that is also reached directly counts once.
        let shares: Vec<Location> = self.servers.list().into_iter().flat_map(|s| s.shares).collect();
        for l in found.iter_mut().filter(|l| l.kind == LocationKind::NetworkMount) {
            if let Some(twin) = shares.iter().find(|s| same_disk(s.space, l.space)) {
                l.space_group = twin.space_group.clone();
            }
        }
        found
    }

    // --- Files ---

    pub fn list(&self, target: &Target) -> Result<Vec<ListedEntry>> {
        let entries = self.volume(&target.location)?.list(&target.path)?;
        let totals = self.scan(&target.location).and_then(|s| read(&s.tree).children(&target.path)).unwrap_or_default();
        Ok(entries
            .into_iter()
            .map(|entry| {
                let known = if entry.kind == EntryKind::Dir { totals.get(&entry.name) } else { None };
                ListedEntry { total: known.map(|t| t.bytes), files: known.map(|t| t.files), entry }
            })
            .collect())
    }

    pub fn create_dir(&self, parent: &Target, name: &str) -> Result<()> {
        let volume = self.volume(&parent.location)?;
        check_new_name(name, volume.windows_names())?;
        volume.create_dir(&parent.path.join(name)?)?;
        self.refresh(&parent.location, &parent.path, &[name.to_owned()], &Task::new());
        Ok(())
    }

    pub fn rename(&self, target: &Target, new_name: &str) -> Result<()> {
        let volume = self.volume(&target.location)?;
        let parent = target.path.parent().ok_or_else(|| unknown(&target.location))?;
        check_new_name(new_name, volume.windows_names())?;
        let to = parent.join(new_name)?;
        volume.rename(&target.path, &to)?;
        if let Some(scan) = self.scan(&target.location) {
            write(&scan.tree).rename(&target.path, &to);
            scan.dirty.store(true, Relaxed);
        }
        Ok(())
    }

    pub fn open_file(self: &Arc<Self>, target: Target) -> Result<()> {
        let volume = self.volume(&target.location)?;
        if let Some(path) = volume.local_path(&target.path) {
            return (self.open_path)(path);
        }
        let name = target.path.file_name().ok_or_else(|| unknown(&target.location))?.to_owned();
        if may_run(&name) {
            return Err(
                Error::new(ErrorCode::Unsupported, "a program is not started from a share: copy it first").at(name)
            );
        }
        let core = self.clone();
        self.jobs.start(JobKind::Open, name.clone(), target.location, move |job| {
            let folder = core.folders.cache.join("open").join(format!("{:x}", crate::jobs::now_ms()));
            fs::create_dir_all(&folder)?;
            let copy = folder.join(local_name(&name));
            job.task.set_total(volume.stat(&target.path)?.size, 1);
            let mut from = volume.open_read(&target.path)?;
            let result = (|| {
                let mut to = fs::File::create_new(&copy)?;
                let mut block = vec![0; 1 << 20];
                loop {
                    job.task.check()?;
                    let n = from.read(&mut block)?;
                    if n == 0 {
                        break;
                    }
                    to.write_all(&block[..n])?;
                    job.task.add_bytes(n as u64);
                }
                // Changes would be lost: they do not go back to the share.
                let mut rights = to.metadata()?.permissions();
                rights.set_readonly(true);
                to.set_permissions(rights)?;
                Ok::<_, Error>(())
            })();
            if let Err(e) = result {
                let _ = fs::remove_dir_all(&folder);
                return Err(e);
            }
            (core.open_path)(copy)?;
            Ok(Output::default())
        });
        Ok(())
    }

    pub fn local_path(&self, target: &Target) -> Result<PathBuf> {
        self.volume(&target.location)?
            .local_path(&target.path)
            .ok_or_else(|| Error::new(ErrorCode::Unsupported, "not on this computer"))
    }

    // --- Scans ---

    fn scan_file(&self, location: &str) -> PathBuf {
        let mut h = DefaultHasher::new();
        location.hash(&mut h);
        self.folders.data.join("scans").join(format!("{:016x}.scan", h.finish()))
    }

    fn scan(&self, location: &str) -> Option<Arc<Scan>> {
        if let Some(known) = lock(&self.scans).get(location) {
            return known.clone();
        }
        let loaded = fs::File::open(self.scan_file(location)).ok().and_then(|f| {
            ScanTree::load(std::io::BufReader::new(f))
                .map_err(|e| log::warn!("saved scan of {location} ignored: {e}"))
                .ok()
        });
        let scan = loaded.map(|tree| Arc::new(Scan { tree: RwLock::new(tree), dirty: AtomicBool::new(false) }));
        lock(&self.scans).entry(location.to_owned()).or_insert(scan).clone()
    }

    fn save_scans(&self) {
        let dirty: Vec<(String, Arc<Scan>)> = lock(&self.scans)
            .iter()
            .filter_map(|(id, s)| Some((id.clone(), s.clone()?)))
            .filter(|(_, s)| s.dirty.swap(false, Relaxed))
            .collect();
        for (location, scan) in dirty {
            let file = self.scan_file(&location);
            let temp = file.with_extension("part");
            let result = (|| {
                let mut out = std::io::BufWriter::new(fs::File::create(&temp)?);
                read(&scan.tree).save(&mut out)?;
                out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
                fs::rename(&temp, &file)?;
                Ok::<_, Error>(())
            })();
            if let Err(e) = result {
                log::error!("scan of {location} not saved: {e}");
                let _ = fs::remove_file(&temp);
            }
        }
    }

    /// Forgets the server, its password and the scans of its shares.
    pub fn forget_server(&self, id: &str) -> Result<()> {
        let shares = self.servers.list().into_iter().find(|s| s.id == id).map(|s| s.shares).unwrap_or_default();
        self.servers.forget(id)?;
        for share in shares {
            lock(&self.scans).remove(&share.id);
            let _ = fs::remove_file(self.scan_file(&share.id));
        }
        Ok(())
    }

    pub fn start_scan(self: &Arc<Self>, location: &str) -> Result<u64> {
        if let Some(id) = self.jobs.running_scan(location) {
            return Ok(id);
        }
        let volume = self.volume(location)?;
        let (exclude, threads) = match volume.local_path(&RelPath::root()) {
            Some(root) => (scan::default_exclusions(&root), scan::LOCAL_THREADS),
            None => (Vec::new(), scan::NETWORK_THREADS),
        };
        let core = self.clone();
        let place = location.to_owned();
        Ok(self.jobs.start(JobKind::Scan, title_of(location), location.to_owned(), move |job| {
            if let Ok(space) = volume.space() {
                // What is used is close to what will be found, enough for a progress bar.
                job.task.set_total(space.total.saturating_sub(space.free), 0);
            }
            let tree = scan::scan(&*volume, &RelPath::root(), &exclude, threads, &job.task)?;
            let scan = Arc::new(Scan { tree: RwLock::new(tree), dirty: AtomicBool::new(true) });
            lock(&core.scans).insert(place, Some(scan));
            core.save_scans();
            Ok(Output::default())
        }))
    }

    pub fn scan_info(&self, location: &str) -> Option<LocatedScanInfo> {
        let info = read(&self.scan(location)?.tree).info();
        Some(LocatedScanInfo { location: location.to_owned(), info })
    }

    pub fn treemap(&self, target: &Target, width: f64, height: f64) -> Result<Vec<Tile>> {
        self.with_tree(target, |t| t.treemap(&target.path, width, height))
    }
    pub fn top_files(&self, target: &Target, count: usize) -> Result<Vec<FileHit>> {
        self.with_tree(target, |t| t.top_files(&target.path, count.min(1000)))
    }
    pub fn categories(&self, target: &Target) -> Result<Vec<CategoryStat>> {
        self.with_tree(target, |t| t.by_category(&target.path))
    }
    fn with_tree<T>(&self, target: &Target, ask: impl FnOnce(&ScanTree) -> T) -> Result<T> {
        let absent = || Error::new(ErrorCode::NotFound, "not in the scan").at(&target.path);
        let scan = self.scan(&target.location).ok_or_else(absent)?;
        let tree = read(&scan.tree);
        tree.lookup(&target.path).ok_or_else(absent)?;
        Ok(ask(&tree))
    }

    /// Brings the scan up to date for one folder: what is gone, what is new, and the items
    /// called `touched`, which are read again. Without effect on a location never scanned.
    fn refresh(&self, location: &str, dir: &RelPath, touched: &[String], task: &Task) {
        let Some(scan) = self.scan(location) else { return };
        let result = (|| {
            let volume = self.volume(location)?;
            let Some(known) = read(&scan.tree).children(dir) else { return Ok(()) };
            let entries = volume.list(dir)?;
            let present: HashSet<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            let gone: Vec<String> = known
                .keys()
                .cloned()
                .chain(touched.iter().cloned())
                .filter(|name| !present.contains(name.as_str()))
                .collect();
            for name in gone {
                write(&scan.tree).remove(&dir.join(&name)?);
            }
            let touched: HashSet<&str> = touched.iter().map(String::as_str).collect();
            for e in entries.iter().filter(|e| e.addressable) {
                let path = dir.join(&e.name)?;
                let stale = touched.contains(e.name.as_str())
                    || match e.kind {
                        EntryKind::Dir => false,
                        _ => read(&scan.tree).lookup(&path).is_none_or(|t| t.bytes != e.on_disk),
                    };
                if stale {
                    let sub = scan::scan(&*volume, &path, &[], scan::NETWORK_THREADS, task)?;
                    write(&scan.tree).insert_subtree(sub)?;
                }
            }
            Ok::<_, Error>(())
        })();
        scan.dirty.store(true, Relaxed);
        if let Err(e) = result {
            log::warn!("the scan of {location} was not brought up to date: {e}");
        }
    }

    // --- Copy, move, delete ---

    /// All the sources come from the same folder view, hence from the same location.
    fn one_location(targets: &[Target]) -> Result<(String, Vec<RelPath>)> {
        let first = targets.first().ok_or_else(|| Error::new(ErrorCode::NotFound, "nothing selected"))?;
        if targets.iter().any(|t| t.location != first.location) {
            return Err(Error::new(ErrorCode::Unsupported, "sources from several locations"));
        }
        if let Some(root) = targets.iter().find(|t| t.path.is_root()) {
            return Err(Error::new(ErrorCode::Unsupported, "a whole location cannot be used here").at(&root.location));
        }
        Ok((first.location.clone(), targets.iter().map(|t| t.path.clone()).collect()))
    }

    pub fn check_transfer(
        &self,
        kind: TransferKind,
        sources: &[Target],
        destination: &Target,
    ) -> Result<TransferCheck> {
        let (location, paths) = Self::one_location(sources)?;
        let (src, dst) = (self.volume(&location)?, self.volume(&destination.location)?);
        let same = location == destination.location;
        ops::check_transfer(&*src, &paths, &*dst, &destination.path, same, kind == TransferKind::Move, &Task::new())
    }

    pub fn start_transfer(
        self: &Arc<Self>,
        kind: TransferKind,
        sources: Vec<Target>,
        destination: Target,
        conflict: Conflict,
    ) -> Result<u64> {
        let (location, paths) = Self::one_location(&sources)?;
        let (src, dst) = (self.volume(&location)?, self.volume(&destination.location)?);
        let same = location == destination.location;
        let core = self.clone();
        let job_kind = if kind == TransferKind::Copy { JobKind::Copy } else { JobKind::Move };
        Ok(self.jobs.start(job_kind, title_of_paths(&paths), destination.location.clone(), move |job| {
            if !same {
                refuse_same_folder(&*src, &paths, &*dst, &destination.path, &job.task)?;
            }
            let run = if kind == TransferKind::Copy { ops::copy } else { ops::move_ };
            let result = run(&*src, &paths, &*dst, &destination.path, conflict, same, &job.task);
            // Also after a failure or a cancellation: a part was done.
            let names: Vec<String> = paths.iter().filter_map(|p| p.file_name()).map(Into::into).collect();
            core.refresh(&destination.location, &destination.path, &names, &Task::new());
            if kind == TransferKind::Move {
                core.refresh_parents(&location, &paths);
            }
            core.servers.refresh_spaces();
            Ok(Output { report: Some(result?), archive: None })
        }))
    }

    fn refresh_parents(&self, location: &str, paths: &[RelPath]) {
        let mut by_parent: HashMap<RelPath, Vec<String>> = HashMap::new();
        for p in paths {
            if let (Some(parent), Some(name)) = (p.parent(), p.file_name()) {
                by_parent.entry(parent).or_default().push(name.to_owned());
            }
        }
        for (parent, names) in by_parent {
            self.refresh(location, &parent, &names, &Task::new());
        }
    }

    pub fn start_delete(self: &Arc<Self>, targets: Vec<Target>, permanent: bool) -> Result<u64> {
        let (location, paths) = Self::one_location(&targets)?;
        let volume = self.volume(&location)?;
        if !permanent && !volume.has_trash() {
            return Err(Error::new(ErrorCode::Unsupported, "no trash on this location"));
        }
        let mode = if permanent { DeleteMode::Permanent } else { DeleteMode::Trash };
        let core = self.clone();
        Ok(self.jobs.start(JobKind::Delete, title_of_paths(&paths), location.clone(), move |job| {
            let result = ops::delete(&*volume, &paths, mode, &job.task);
            core.refresh_parents(&location, &paths);
            core.servers.refresh_spaces();
            Ok(Output { report: Some(result?), archive: None })
        }))
    }

    // --- Archives ---

    pub fn plan_archive(&self, target: &Target) -> Result<ArchivePlan> {
        archive::plan(&*self.volume(&target.location)?, &target.path, ArchiveFormat::Zip, &Task::new())
    }

    pub fn start_archive(self: &Arc<Self>, target: Target, name: String, format: ArchiveFormat) -> Result<u64> {
        let volume = self.volume(&target.location)?;
        check_new_name(&name, volume.windows_names())?;
        let core = self.clone();
        let title = target.path.file_name().unwrap_or_default().to_owned();
        Ok(self.jobs.start(JobKind::Archive, title, target.location.clone(), move |job| {
            let outcome =
                archive::create(&*volume, &target.path, &name, format, &job.task, &|phase| job.set_phase(phase))?;
            if let Some(parent) = target.path.parent() {
                core.refresh(&target.location, &parent, std::slice::from_ref(&name), &Task::new());
            }
            core.servers.refresh_spaces();
            let r = outcome.report;
            let result = ArchiveResult {
                archive: Target { location: target.location.clone(), path: r.archive },
                source: target,
                files: r.files,
                source_bytes: r.source_bytes,
                archive_bytes: r.archive_bytes,
                skipped: r.skipped,
                can_delete_source: r.can_delete_source,
                source_to_trash: volume.has_trash(),
            };
            Ok(Output { report: None, archive: Some((result, outcome.manifest)) })
        }))
    }

    pub fn delete_archive_source(self: &Arc<Self>, job_id: u64) -> Result<u64> {
        let (result, manifest) = self
            .jobs
            .take_manifest(job_id)
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "no source to delete for this archive"))?;
        let volume = self.volume(&result.source.location).inspect_err(|_| {
            self.jobs.restore_manifest(job_id, manifest.clone());
        })?;
        let core = self.clone();
        let title = result.source.path.file_name().unwrap_or_default().to_owned();
        Ok(self.jobs.start(JobKind::DeleteSource, title, result.source.location.clone(), move |job| {
            let source = &result.source;
            let deleted = archive::delete_source(
                &*volume,
                &source.path,
                &result.archive.path,
                &manifest,
                result.source_to_trash,
                &job.task,
            );
            if deleted.is_err() {
                core.jobs.restore_manifest(job_id, manifest.clone());
            }
            core.refresh_parents(&source.location, std::slice::from_ref(&source.path));
            core.servers.refresh_spaces();
            deleted?;
            Ok(Output::default())
        }))
    }
}

/// Two locations can lead to the same folder: two shares of a server, or a share that is
/// also mounted by the system. Moving a file onto itself would then delete it, and copying a
/// folder into itself would never end. A file with a random name, created in the
/// destination, tells whether the sources can see it.
fn refuse_same_folder(
    src: &dyn Volume,
    sources: &[RelPath],
    dst: &dyn Volume,
    dst_dir: &RelPath,
    task: &Task,
) -> Result<()> {
    if !same_disk(src.space().ok(), dst.space().ok()) {
        return Ok(());
    }
    let name = format!(".arpent-{:x}-{:x}.probe", crate::jobs::now_ms(), std::process::id());
    let probe = dst_dir.join(&name)?;
    dst.create_new(&probe)?.finish()?;
    let seen = (|| {
        for source in sources {
            if let Some(parent) = source.parent()
                && src.list(&parent)?.iter().any(|e| e.name == name)
            {
                return Ok(true);
            }
            if src.stat(source)?.kind != EntryKind::Dir {
                continue;
            }
            let mut folders = vec![source.clone()];
            while let Some(folder) = folders.pop() {
                task.check()?;
                for e in src.list(&folder).unwrap_or_default() {
                    if e.name == name {
                        return Ok(true);
                    }
                    if e.kind == EntryKind::Dir && e.addressable {
                        folders.push(folder.join(&e.name)?);
                    }
                }
            }
        }
        Ok::<_, Error>(false)
    })();
    dst.remove_file(&probe)?;
    if seen? {
        return Err(Error::new(ErrorCode::IntoItself, "both locations lead to the same folder").at(dst_dir));
    }
    Ok(())
}

/// Files that the system would execute instead of showing.
fn may_run(name: &str) -> bool {
    const SCRIPTS: &[&str] = &[
        "exe",
        "com",
        "bat",
        "cmd",
        "ps1",
        "psm1",
        "vbs",
        "vbe",
        "js",
        "jse",
        "wsf",
        "wsh",
        "hta",
        "scr",
        "pif",
        "cpl",
        "msi",
        "msp",
        "msc",
        "reg",
        "lnk",
        "url",
        "jar",
        "sh",
        "bash",
        "zsh",
        "run",
        "desktop",
        "appimage",
        "py",
        "pyw",
        "pl",
        "rb",
        "chm",
        "scf",
        "inf",
        "application",
        "gadget",
        "website",
        "settingcontent-ms",
        "library-ms",
        "search-ms",
        "deb",
        "rpm",
        "flatpakref",
    ];
    let name = name.trim_end_matches([' ', '.']);
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    SCRIPTS.contains(&extension.as_str()) || scan::category_of(name) == Category::Program
}

/// A name from a share, made acceptable for a local file.
fn local_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c < ' ' || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let clean = clean.trim_end_matches([' ', '.']);
    if check_new_name(clean, true).is_ok() { clean.to_owned() } else { format!("_{clean}") }
}

fn title_of(location: &str) -> String {
    location.split_once(':').map_or(location, |(_, rest)| rest).to_owned()
}

fn title_of_paths(paths: &[RelPath]) -> String {
    let first = paths.first().and_then(|p| p.file_name()).unwrap_or_default();
    if paths.len() > 1 { format!("{first} (+{})", paths.len() - 1) } else { first.to_owned() }
}

fn read<T>(l: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(|e| e.into_inner())
}
fn write<T>(l: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests;
