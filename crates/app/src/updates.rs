//! Looks for a newer version of Arpent, and installs it when the user says so.
//!
//! The answer of the server is not trusted: a package is only installed if it carries the
//! signature of Omniatek for exactly the version that was announced (`requireSignedVersion`).
use crate::{
    core::{Core, lock},
    jobs::now_ms,
};
use arpent_engine::{Error, ErrorCode, Result};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::{Error as UpdaterError, Update, UpdaterExt};
use tokio::sync::Notify;

const DAY: i64 = 24 * 3600 * 1000;
/// How long "Later" keeps the message away.
const LATER: i64 = 7 * DAY;
const MAX_NOTES: usize = 6000;

/// How a new version gets installed here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum How {
    /// Arpent replaces itself and starts again.
    Direct,
    /// Same, after the password of an administrator: the system package.
    #[cfg_attr(windows, allow(dead_code))]
    Password,
    /// Only from the download page.
    Page,
}

/// `UpdateInfo` in `api.ts`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current: String,
    pub notes: String,
    pub notes_fr: Option<String>,
    pub how: How,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Memory {
    checked_at: i64,
    later: Option<Later>,
}

#[derive(Serialize, Deserialize)]
struct Later {
    version: String,
    until: i64,
}

impl Memory {
    fn is_due(&self, now: i64) -> bool {
        // A clock that was set back must not stop the checks for ever.
        !(0..DAY).contains(&(now - self.checked_at))
    }
    fn is_put_off(&self, version: &str, now: i64) -> bool {
        self.later.as_ref().is_some_and(|l| l.version == version && (0..=LATER).contains(&(l.until - now)))
    }
}

pub struct Updates {
    file: PathBuf,
    memory: Mutex<Memory>,
    found: Mutex<Option<Update>>,
    /// Verified package of a version whose installation failed: a new attempt starts there.
    package: Mutex<Option<(String, Vec<u8>)>>,
    installing: AtomicBool,
    cancel: Notify,
}

#[derive(Clone, Serialize)]
struct Download {
    done: u64,
    total: Option<u64>,
}

impl Updates {
    pub fn new(file: PathBuf) -> Self {
        let memory = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self {
            file,
            memory: Mutex::new(memory),
            found: Mutex::default(),
            package: Mutex::default(),
            installing: AtomicBool::new(false),
            cancel: Notify::new(),
        }
    }

    fn remember(&self, change: impl FnOnce(&mut Memory)) {
        let mut memory = lock(&self.memory);
        change(&mut memory);
        if let Err(e) = serde_json::to_vec(&*memory).map_err(Into::into).and_then(|b| std::fs::write(&self.file, b)) {
            log::warn!("the date of the last check was not saved: {e}");
        }
    }

    /// `asked`: by the user, so at once and whatever was put off.
    pub async fn check(&self, app: &AppHandle, core: &Arc<Core>, asked: bool) -> Result<Option<UpdateInfo>> {
        let now = now_ms();
        if !asked && (!core.servers.settings().updates || !lock(&self.memory).is_due(now)) {
            return Ok(None);
        }
        // Windows: called just before the installer starts and this process ends.
        // Not `cleanup_before_exit`, which hides the window: if the installer cannot start, the
        // user has to see why.
        let closing = core.clone();
        let ready = move || closing.close();
        let updater = app.updater_builder().timeout(Duration::from_secs(20)).on_before_exit(ready);
        let updater = updater.build().map_err(explain)?;
        let found = updater.check().await.map_err(explain)?;
        self.remember(|m| m.checked_at = now);
        let info = found.as_ref().map(describe);
        // The time limit above is for this question only, not for the package.
        *lock(&self.found) = found;
        Ok(info.filter(|i| asked || !lock(&self.memory).is_put_off(&i.version, now)))
    }

    pub fn put_off(&self, version: String) {
        self.remember(|m| m.later = Some(Later { version, until: now_ms() + LATER }));
    }

    pub fn cancel(&self) {
        self.cancel.notify_waiters();
    }

    /// Does not come back when it succeeds: Arpent closes, and the new version starts.
    pub async fn install(&self, app: &AppHandle, core: &Arc<Core>) -> Result<()> {
        if self.installing.swap(true, SeqCst) {
            return Err(Error::new(ErrorCode::Busy, "already installing"));
        }
        let result = self.run(app, core).await;
        self.installing.store(false, SeqCst);
        result
    }

    async fn run(&self, app: &AppHandle, core: &Arc<Core>) -> Result<()> {
        let update = lock(&self.found).clone();
        let update = update.ok_or_else(|| Error::new(ErrorCode::NotFound, "no update was found"))?;
        let how = how();
        if how == How::Page {
            return Err(Error::new(ErrorCode::Unsupported, "this copy cannot replace itself"));
        }
        nothing_running(core)?;

        let kept = lock(&self.package).take().filter(|(version, _)| *version == update.version);
        let package = match kept {
            Some((_, package)) => {
                let size = package.len() as u64;
                let _ = app.emit("update", Download { done: size, total: Some(size) });
                package
            }
            None => self.download(app, &update).await?,
        };
        nothing_running(core)?;
        let (app, core) = (app.clone(), core.clone());
        let work = tauri::async_runtime::spawn_blocking(move || {
            let installed = update.verify(&package).map_err(explain).and_then(|()| match how {
                How::Password => install_package(&package),
                _ => update.install(&package).map_err(explain),
            });
            if let Err(e) = installed {
                return Err((e, update.version, package));
            }
            // The window accepts nothing meanwhile, but what runs is never cut.
            while core.jobs.running() > 0 {
                std::thread::sleep(Duration::from_millis(300));
            }
            core.close();
            app.restart()
        });
        match work.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err((e, version, package))) => {
                if e.code != ErrorCode::UpdateRefused {
                    *lock(&self.package) = Some((version, package));
                }
                Err(e)
            }
            Err(e) => Err(Error::new(ErrorCode::Io, e.to_string())),
        }
    }

    async fn download(&self, app: &AppHandle, update: &Update) -> Result<Vec<u8>> {
        let mut done = 0;
        let mut shown = Instant::now() - Duration::from_secs(1);
        let download = update.download(
            |n, total| {
                done += n as u64;
                if shown.elapsed() >= Duration::from_millis(100) || Some(done) == total {
                    shown = Instant::now();
                    let _ = app.emit("update", Download { done, total });
                }
            },
            || {},
        );
        // Dropping the download stops it.
        tokio::select! {
            package = download => package.map_err(explain),
            () = self.cancel.notified() => Err(Error::cancelled()),
        }
    }
}

/// Closing in the middle of a copy or of a deletion is never a surprise.
fn nothing_running(core: &Core) -> Result<()> {
    match core.jobs.running() {
        0 => Ok(()),
        n => Err(Error::new(ErrorCode::Busy, format!("{n} operations are running"))),
    }
}

fn describe(update: &Update) -> UpdateInfo {
    let short = |s: &str| s.chars().take(MAX_NOTES).collect::<String>();
    UpdateInfo {
        version: update.version.clone(),
        current: update.current_version.clone(),
        notes: short(update.body.as_deref().unwrap_or_default()),
        notes_fr: update.raw_json.get("notesFr").and_then(|n| n.as_str()).map(short),
        how: how(),
    }
}

fn explain(e: UpdaterError) -> Error {
    use UpdaterError as U;
    let code = match e {
        U::Reqwest(_) => ErrorCode::Unreachable,
        // The server answers, but not with a version or a package.
        U::Network(_) | U::ReleaseNotFound | U::TargetNotFound(_) | U::TargetsNotFound(_) => ErrorCode::NotFound,
        U::Minisign(_)
        | U::Base64(_)
        | U::SignatureUtf8(_)
        | U::SignedVersionMismatch { .. }
        | U::MissingSignedVersion
        | U::InvalidUpdaterFormat => ErrorCode::UpdateRefused,
        _ => ErrorCode::Io,
    };
    Error::new(code, e.to_string())
}

#[cfg(windows)]
fn how() -> How {
    use tauri::utils::{config::BundleType, platform::bundle_type};
    if bundle_type() == Some(BundleType::Nsis) { How::Direct } else { How::Page }
}

#[cfg(windows)]
fn install_package(_: &[u8]) -> Result<()> {
    Err(Error::new(ErrorCode::Unsupported, "no system package here"))
}

#[cfg(not(windows))]
const PKEXEC: &str = "/usr/bin/pkexec";
#[cfg(not(windows))]
const APT: &str = "/usr/bin/apt-get";

#[cfg(not(windows))]
fn how() -> How {
    use std::path::Path;
    use tauri::utils::{config::BundleType, platform::bundle_type};
    let writable = |file: &Path| std::fs::OpenOptions::new().append(true).open(file).is_ok();
    match bundle_type() {
        Some(BundleType::Deb) if Path::new(PKEXEC).exists() && Path::new(APT).exists() => How::Password,
        // A running AppImage cannot be opened for writing: what counts is its folder.
        Some(BundleType::AppImage) => match std::env::var_os("APPIMAGE").map(PathBuf::from) {
            Some(file) if file.is_file() && file.parent().is_some_and(|d| can_create_in(d) || writable(&file)) => {
                How::Direct
            }
            _ => How::Page,
        },
        _ => How::Page,
    }
}

#[cfg(not(windows))]
fn can_create_in(folder: &std::path::Path) -> bool {
    let probe = folder.join(format!(".arpent-{:x}.probe", now_ms()));
    let created = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    created && std::fs::remove_file(probe).is_ok()
}

/// The package was verified: the system asks for the password, and `apt-get` installs it with
/// what it needs. The own way of the updater asks again and again after a refusal.
#[cfg(not(windows))]
fn install_package(package: &[u8]) -> Result<()> {
    use std::{io::Write, process::Command};
    if !package.starts_with(b"!<arch>\ndebian-binary") {
        return Err(Error::new(ErrorCode::UpdateRefused, "not a Debian package"));
    }
    let mut file = tempfile::Builder::new().prefix("arpent-").suffix(".deb").tempfile()?;
    file.write_all(package)?;
    file.as_file().sync_all()?;
    let output = Command::new(PKEXEC)
        .args([APT, "-o", "DPkg::Lock::Timeout=120", "install", "--yes", "--no-remove"])
        .arg(file.path())
        .output()?;
    match output.status.code() {
        Some(0) => Ok(()),
        // The user closed the window that asks for the password.
        Some(126) => Err(Error::cancelled()),
        // 127: a wrong password, or nothing to ask for it on this desktop.
        code => {
            let text = String::from_utf8_lossy(&output.stderr);
            let last: Vec<&str> = text.lines().rev().take(3).collect();
            Err(Error::new(ErrorCode::Io, format!("installation, code {code:?}: {}", last.join(" / "))))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn once_a_day_and_later_means_a_week() {
        let now = 1_800_000_000_000;
        let mut m = Memory::default();
        assert!(m.is_due(now));
        m.checked_at = now - DAY / 2;
        assert!(!m.is_due(now));
        m.checked_at = now + 10 * DAY;
        assert!(m.is_due(now), "a clock set back");
        m.later = Some(Later { version: "1.2.0".into(), until: now + DAY });
        assert!(m.is_put_off("1.2.0", now) && !m.is_put_off("1.3.0", now) && !m.is_put_off("1.2.0", now + 2 * DAY));
        m.later = Some(Later { version: "1.2.0".into(), until: now + 400 * DAY });
        assert!(!m.is_put_off("1.2.0", now));
    }
}
