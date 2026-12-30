//! Settings and list of servers, kept in one JSON file. Passwords are never in it: see
//! [`crate::credentials`].
use crate::{Error, ErrorCode, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

const FILE: &str = "settings.json";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    #[default]
    Auto,
    Fr,
    En,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    Auto,
    Light,
    Dark,
}

/// What the interface reads and writes (`Settings` in `api.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub language: Language,
    pub theme: Theme,
    pub show_hidden: bool,
    /// Look for a new version of the application once a day.
    pub updates: bool,
    /// Folders open in place, below their row, instead of replacing the list.
    pub tree: bool,
    /// Look for servers on the local network.
    pub discovery: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::Auto,
            theme: Theme::Auto,
            show_hidden: false,
            updates: true,
            tree: false,
            discovery: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedServer {
    pub id: String,
    pub name: String,
    pub address: String,
    /// Added by hand: kept even when it is off.
    #[serde(default)]
    pub manual: bool,
    /// The last successful connection was made as a guest.
    #[serde(default)]
    pub guest: bool,
    #[serde(default)]
    pub username: Option<String>,
}

/// Content of the file. Separate from [`Settings`] so that saving what the interface sends
/// cannot erase the servers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Stored {
    #[serde(flatten)]
    pub settings: Settings,
    pub servers: Vec<SavedServer>,
}

impl Stored {
    /// Field by field: a value written by a newer version only loses itself.
    fn from_json(mut object: Map<String, Value>) -> Self {
        fn take<T: DeserializeOwned>(object: &mut Map<String, Value>, key: &str) -> Option<T> {
            serde_json::from_value(object.remove(key)?).ok()
        }
        let default = Settings::default();
        let servers = take::<Vec<Value>>(&mut object, "servers").unwrap_or_default();
        Self {
            settings: Settings {
                language: take(&mut object, "language").unwrap_or(default.language),
                theme: take(&mut object, "theme").unwrap_or(default.theme),
                show_hidden: take(&mut object, "showHidden").unwrap_or(default.show_hidden),
                updates: take(&mut object, "updates").unwrap_or(default.updates),
                tree: take(&mut object, "tree").unwrap_or(default.tree),
                discovery: take(&mut object, "discovery").unwrap_or(default.discovery),
            },
            servers: servers.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect(),
        }
    }
}

pub struct Store {
    dir: PathBuf,
    /// Two saves at the same time would share the temporary file.
    writing: Mutex<()>,
}

impl Store {
    /// The folder is created at the first save.
    pub fn open(dir: PathBuf) -> Self {
        Self { dir, writing: Mutex::new(()) }
    }

    /// A missing file gives the defaults. So does an unreadable content, which is first moved
    /// to `settings.json.bad`. An error means the file is there but cannot be read: do not
    /// save over it.
    pub fn load(&self) -> Result<Stored> {
        let path = self.dir.join(FILE);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Stored::default()),
            Err(e) => return Err(Error::from(e).at(path.display())),
        };
        match serde_json::from_slice(&bytes) {
            Ok(Value::Object(object)) => Ok(Stored::from_json(object)),
            _ => {
                let bad = self.dir.join(format!("{FILE}.bad"));
                log::warn!("{} is corrupted, kept as {}", path.display(), bad.display());
                fs::rename(&path, &bad).map_err(|e| Error::from(e).at(path.display()))?;
                Ok(Stored::default())
            }
        }
    }

    pub fn save(&self, stored: &Stored) -> Result<()> {
        let json =
            serde_json::to_vec_pretty(stored).map_err(|e| Error::new(ErrorCode::Io, format!("settings: {e}")))?;
        let _guard = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.dir.join(FILE);
        let temporary = self.dir.join(format!("{FILE}.{}.tmp", std::process::id()));
        fs::create_dir_all(&self.dir)
            .and_then(|()| write_synced(&temporary, &json))
            .and_then(|()| fs::rename(&temporary, &path))
            .map_err(|e| {
                let _ = fs::remove_file(&temporary);
                Error::from(e).at(path.display())
            })
    }
}

fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // Server names and user names are nobody else's business.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_newer_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("new"));
        assert_eq!(store.load().unwrap(), Stored::default());

        let server = SavedServer {
            id: "nas".into(),
            name: "NAS".into(),
            address: "nas:4445".into(),
            manual: true,
            guest: false,
            username: Some("someone".into()),
        };
        let stored = Stored { settings: Settings { show_hidden: true, ..Default::default() }, servers: vec![server] };
        store.save(&stored).unwrap();
        store.save(&stored).unwrap();
        assert_eq!(store.load().unwrap(), stored);
        assert_eq!(fs::read_dir(dir.path().join("new")).unwrap().count(), 1, "no temporary file left");

        let newer = r#"{"language":"de","theme":"dark","future":[1],"servers":[
            {"id":"a","name":"A","address":"a","sshPort":22},{"unexpected":true}]}"#;
        fs::write(dir.path().join("new").join(FILE), newer).unwrap();
        let read = store.load().unwrap();
        assert_eq!((read.settings.language, read.settings.theme), (Language::Auto, Theme::Dark));
        assert!(read.settings.discovery);
        assert_eq!(read.servers.len(), 1);
    }

    #[test]
    fn corrupted_file_is_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into());
        for content in [&b"{\"theme\":\"da"[..], b"\xff\x00", b"[]", b""] {
            fs::write(dir.path().join(FILE), content).unwrap();
            assert_eq!(store.load().unwrap(), Stored::default());
            assert_eq!(fs::read(dir.path().join("settings.json.bad")).unwrap(), content);
            assert!(!dir.path().join(FILE).exists());
        }
    }
}
