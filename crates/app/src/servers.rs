//! The SMB servers: known, found on the network, connected.
use arpent_engine::{
    Error, ErrorCode, Location, LocationKind, Result, Space, Task, Volume,
    credentials::{CredentialStore, StoredCredentials},
    discovery::{self, FoundServer},
    fs::smb::{SmbCredentials, SmbLogin, SmbServer, SmbVolume},
    settings::{SavedServer, Settings, Store, Stored},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    net::IpAddr,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

const DISCOVERY_TIME: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ServerState {
    Idle,
    Connecting,
    Connected,
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ServerAccess {
    Unknown,
    Guest,
    Session,
    Saved,
    Required,
}

/// `Server` in `api.ts`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub id: String,
    pub name: String,
    pub address: String,
    pub manual: bool,
    pub state: ServerState,
    pub access: ServerAccess,
    pub username: Option<String>,
    /// The name now answers at another address. See [`Credentials::address`].
    pub seen_at: Option<String>,
    pub shares: Vec<Location>,
    pub error: Option<Error>,
}

/// Typed in the sign-in dialog. No `Debug`: it holds a password.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credentials {
    pub username: String,
    pub password: String,
    pub remember: bool,
    /// The new address that the dialog showed: without it, the password only goes to the
    /// address already in use.
    pub address: Option<String>,
}

struct Slot {
    view: Server,
    /// Where discovery last saw this name, when it is not the address in use.
    ///
    /// Anybody on the network can announce any name. A saved password only goes to the
    /// address it was typed for: at a new address, the user is asked again.
    seen_at: Option<String>,
    connection: Option<SmbServer>,
    volumes: HashMap<String, Arc<SmbVolume>>,
    /// Kept for the reconnections of this session when the user did not want it saved.
    session: Option<StoredCredentials>,
}

pub struct Servers {
    slots: Mutex<BTreeMap<String, Slot>>,
    stored: Mutex<Stored>,
    store: Store,
    keyring: CredentialStore,
    /// The shares as they were last seen, to show a server that is off.
    shares_file: PathBuf,
    emit: Box<dyn Fn(Vec<Server>) + Send + Sync>,
}

impl Servers {
    pub fn new(
        store: Store,
        keyring: CredentialStore,
        shares_file: PathBuf,
        emit: impl Fn(Vec<Server>) + Send + Sync + 'static,
    ) -> Self {
        let mut shares: HashMap<String, Vec<Location>> =
            std::fs::read(&shares_file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let stored = store.load().unwrap_or_else(|e| {
            log::error!("settings could not be read: {e}");
            Stored::default()
        });
        let slots = stored
            .servers
            .iter()
            .map(|s| {
                let access = match (s.guest, &s.username) {
                    (_, Some(_)) => ServerAccess::Saved,
                    (true, None) => ServerAccess::Guest,
                    (false, None) => ServerAccess::Unknown,
                };
                let mut view = new_view(&s.id, &s.name, &s.address, s.manual, access, s.username.clone());
                view.shares = shares.remove(&s.id).unwrap_or_default();
                (s.id.clone(), Slot::new(view))
            })
            .collect();
        Self { slots: Mutex::new(slots), stored: Mutex::new(stored), store, keyring, shares_file, emit: Box::new(emit) }
    }

    fn slots(&self) -> MutexGuard<'_, BTreeMap<String, Slot>> {
        self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn stored(&self) -> MutexGuard<'_, Stored> {
        self.stored.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn list(&self) -> Vec<Server> {
        self.slots().values().map(|s| s.view.clone()).collect()
    }

    fn publish(&self) {
        (self.emit)(self.list());
    }

    fn update(&self, id: &str, change: impl FnOnce(&mut Slot)) {
        if let Some(slot) = self.slots().get_mut(id) {
            change(slot);
        }
        self.publish();
    }

    // --- Settings, in the same file as the servers ---

    pub fn settings(&self) -> Settings {
        self.stored().settings.clone()
    }

    pub fn save_settings(&self, settings: Settings) -> Result<()> {
        let mut stored = self.stored();
        stored.settings = settings;
        self.store.save(&stored)
    }

    fn remember(&self, view: &Server) {
        let saved = SavedServer {
            id: view.id.clone(),
            name: view.name.clone(),
            address: view.address.clone(),
            manual: view.manual,
            guest: view.access == ServerAccess::Guest,
            username: (view.access == ServerAccess::Saved).then(|| view.username.clone()).flatten(),
        };
        let mut stored = self.stored();
        match stored.servers.iter_mut().find(|s| s.id == saved.id) {
            Some(s) => *s = saved,
            None => stored.servers.push(saved),
        }
        if let Err(e) = self.store.save(&stored) {
            log::error!("settings could not be saved: {e}");
        }
        drop(stored);
        let shares: HashMap<String, Vec<Location>> =
            self.slots().iter().map(|(id, s)| (id.clone(), s.view.shares.clone())).collect();
        if let Err(e) =
            serde_json::to_vec(&shares).map_err(Into::into).and_then(|b| std::fs::write(&self.shares_file, b))
        {
            log::warn!("the list of shares could not be saved: {e}");
        }
    }

    // --- Finding ---

    pub fn discover(&self) -> Result<()> {
        discovery::discover(DISCOVERY_TIME, &|found| self.found(found), &Task::new())
    }

    fn found(&self, found: FoundServer) {
        let Some(address) = found.addresses.first().map(|ip| join_port(ip, found.port)) else { return };
        let known: Vec<String> = found.addresses.iter().map(|ip| join_port(ip, found.port)).collect();
        let id = found.name.trim_end_matches(".local").to_lowercase();
        {
            let mut slots = self.slots();
            let same = slots
                .iter()
                .find(|(key, slot)| **key == id || known.contains(&slot.view.address))
                .map(|(key, _)| key.clone());
            match same.and_then(|key| slots.get_mut(&key)) {
                Some(slot) => {
                    let moved = !known.contains(&slot.view.address)
                        && slot.view.address.to_lowercase().trim_end_matches(".local") != id;
                    slot.seen_at = moved.then_some(address);
                    // It answers again.
                    if slot.view.state == ServerState::Offline {
                        slot.view.state = ServerState::Idle;
                        slot.view.error = None;
                    } else {
                        return;
                    }
                }
                None => {
                    let view = new_view(&id, &found.name, &address, false, ServerAccess::Unknown, None);
                    slots.insert(id, Slot::new(view));
                }
            }
        }
        self.publish();
    }

    pub fn add(&self, text: &str) -> Result<Server> {
        let (host, port) = discovery::parse_address(text)?;
        let address = match (host.parse::<IpAddr>(), port) {
            (Ok(ip), port) => join_port(&ip, port),
            (Err(_), Some(port)) => format!("{host}:{port}"),
            (Err(_), None) => host.clone(),
        };
        let id = address.to_lowercase().trim_end_matches(".local").to_owned();
        let key = {
            let mut slots = self.slots();
            let same =
                slots.iter().find(|(key, s)| **key == id || s.view.address == address).map(|(key, _)| key.clone());
            let key = same.unwrap_or_else(|| {
                let view = new_view(&id, &host, &address, true, ServerAccess::Unknown, None);
                slots.insert(id.clone(), Slot::new(view));
                id
            });
            if let Some(slot) = slots.get_mut(&key) {
                slot.view.manual = true;
            }
            key
        };
        // The outcome is in the state of the server: a server that is off is added too.
        if let Err(e) = self.connect(&key, None) {
            log::info!("{key}: {e}");
        }
        let view = self.view(&key)?;
        self.remember(&view);
        Ok(view)
    }

    pub fn forget(&self, id: &str) -> Result<()> {
        let connection = self.slots().remove(id);
        drop(connection);
        {
            let mut stored = self.stored();
            stored.servers.retain(|s| s.id != id);
            self.store.save(&stored)?;
        }
        self.publish();
        match self.keyring.delete(id) {
            Err(e) if e.code == ErrorCode::KeyringUnavailable => Ok(()),
            other => other,
        }
    }

    fn view(&self, id: &str) -> Result<Server> {
        self.slots().get(id).map(|s| s.view.clone()).ok_or_else(|| unknown(id))
    }

    // --- Connecting ---

    /// Without credentials: those of the session, the saved ones, then guest.
    pub fn connect(&self, id: &str, typed: Option<Credentials>) -> Result<Server> {
        let (view, session, seen_at) = {
            let mut slots = self.slots();
            let slot = slots.get_mut(id).ok_or_else(|| unknown(id))?;
            slot.view.state = ServerState::Connecting;
            slot.view.error = None;
            (slot.view.clone(), slot.session.clone(), slot.seen_at.clone())
        };
        self.publish();

        // Typing the password again is what allows a new address.
        let has_secret = session.is_some() || view.access == ServerAccess::Saved;
        let address = match &seen_at {
            Some(seen) if (typed.is_some() || !has_secret) && !answers(&view.address) => seen.clone(),
            _ => view.address.clone(),
        };
        let mut access = ServerAccess::Guest;
        let mut username = None;
        let mut not_saved = None;
        let result = (|| {
            let login = match typed {
                Some(c) => Some((StoredCredentials { username: c.username, password: c.password }, c.remember, true)),
                None => match session {
                    Some(c) => Some((c, false, false)),
                    None if view.access == ServerAccess::Saved => {
                        // Without the keyring, the password has to be typed.
                        let saved = self.keyring.load(id).unwrap_or_else(|e| {
                            log::warn!("{e}");
                            None
                        });
                        saved.map(|c| (c, false, false))
                    }
                    None => None,
                },
            };
            let Some((credentials, remember, is_new)) = login else {
                return open(&address, SmbLogin::Guest).map_err(|e| match e.code {
                    // `Io`: Windows answers "invalid parameter" to a guest it does not want.
                    ErrorCode::BadCredentials | ErrorCode::AccessDenied | ErrorCode::Io => {
                        Error::new(ErrorCode::AuthRequired, e.detail).at(&view.name)
                    }
                    _ => e,
                });
            };
            username = Some(credentials.username.clone());
            access =
                if view.access == ServerAccess::Saved && !is_new { ServerAccess::Saved } else { ServerAccess::Session };
            let login = SmbLogin::User(SmbCredentials::new(credentials.username.clone(), credentials.password.clone()));
            let opened = open(&address, login).map_err(|e| match &seen_at {
                Some(seen) if !is_new && e.code == ErrorCode::Unreachable => {
                    Error::new(ErrorCode::AuthRequired, format!("{} is now at {seen}", view.name))
                }
                _ => e,
            })?;
            if remember {
                match self.keyring.save(id, &credentials) {
                    Ok(()) => access = ServerAccess::Saved,
                    Err(e) => not_saved = Some(e),
                }
            }
            if let Some(slot) = self.slots().get_mut(id) {
                slot.session = (access == ServerAccess::Session).then_some(credentials);
            }
            Ok(opened)
        })();

        match result {
            Ok(Opened { connection, volumes, mut shares }) => {
                for share in &mut shares {
                    share.id = share_id(id, &share.label);
                    share.address = format!(r"\\{}\{}", view.name, share.label);
                    share.space_group = share.space_group.take().map(|g| format!("smb:{id}:{g}"));
                }
                self.update(id, |slot| {
                    slot.view.address = address;
                    slot.view.state = ServerState::Connected;
                    slot.view.access = access;
                    slot.view.username = username;
                    slot.view.shares = shares;
                    slot.view.error = not_saved;
                    slot.connection = Some(connection);
                    slot.volumes = volumes;
                });
                let view = self.view(id)?;
                self.remember(&view);
                Ok(view)
            }
            Err(e) => {
                self.update(id, |slot| {
                    slot.connection = None;
                    slot.volumes.clear();
                    let refused = matches!(e.code, ErrorCode::AuthRequired | ErrorCode::BadCredentials);
                    slot.view.state =
                        if e.code == ErrorCode::Unreachable { ServerState::Offline } else { ServerState::Idle };
                    if refused {
                        slot.session = None;
                        slot.view.access = ServerAccess::Required;
                    }
                    slot.view.error = Some(e.clone());
                });
                Err(e)
            }
        }
    }

    /// Opens a share, connecting to its server if that needs no question.
    pub fn volume(&self, location: &str) -> Result<Arc<dyn Volume>> {
        let (id, share) = split_id(location)?;
        for attempt in 0..2 {
            let connection = {
                let slots = self.slots();
                let slot = slots.get(id).ok_or_else(|| unknown(id))?;
                if let Some(v) = slot.volumes.get(share) {
                    return Ok(v.clone());
                }
                slot.connection.clone()
            };
            if let Some(connection) = connection {
                let volume = Arc::new(connection.volume(share)?);
                if let Some(slot) = self.slots().get_mut(id) {
                    slot.volumes.insert(share.to_owned(), volume.clone());
                }
                return Ok(volume);
            }
            if attempt == 0 {
                self.connect(id, None)?;
            }
        }
        Err(Error::new(ErrorCode::Unreachable, "not connected").at(location))
    }

    /// Reads the capacities again, after something changed.
    pub fn refresh_spaces(&self) {
        let volumes: Vec<(String, Vec<NamedVolume>)> = self
            .slots()
            .iter()
            .filter(|(_, s)| s.view.state == ServerState::Connected)
            .map(|(id, s)| (id.clone(), s.volumes.iter().map(|(n, v)| (n.clone(), v.clone())).collect()))
            .collect();
        std::thread::scope(|scope| {
            for (id, volumes) in &volumes {
                scope.spawn(move || {
                    let spaces: HashMap<&str, Result<Space>> =
                        volumes.iter().map(|(name, v)| (name.as_str(), v.space())).collect();
                    if let Some(slot) = self.slots().get_mut(id) {
                        if spaces.values().any(|r| r.as_ref().is_err_and(|e| e.code == ErrorCode::Unreachable)) {
                            slot.view.state = ServerState::Offline;
                            slot.connection = None;
                            slot.volumes.clear();
                        }
                        for share in &mut slot.view.shares {
                            if let Some(Ok(space)) = spaces.get(share.label.as_str()) {
                                share.space = Some(*space);
                            }
                        }
                    }
                });
            }
        });
        self.publish();
    }
}

impl Slot {
    fn new(view: Server) -> Self {
        Self { view, seen_at: None, connection: None, volumes: HashMap::new(), session: None }
    }
}

/// Whether an SMB server answers at this address.
fn answers(address: &str) -> bool {
    discovery::parse_address(address)
        .and_then(|(host, port)| SmbServer::connect(&host, port, SmbLogin::Guest))
        .map_or_else(|e| e.code != ErrorCode::Unreachable, |_| true)
}

struct Opened {
    connection: SmbServer,
    volumes: HashMap<String, Arc<SmbVolume>>,
    shares: Vec<Location>,
}

/// Connects and reads every visible share.
fn open(address: &str, login: SmbLogin) -> Result<Opened> {
    let (host, port) = discovery::parse_address(address)?;
    let connection = SmbServer::connect(&host, port, login)?;
    let names: Vec<String> = connection.shares()?.into_iter().filter(|s| !s.hidden).map(|s| s.name).collect();
    let mut volumes = HashMap::new();
    let mut shares = Vec::new();
    for group in names.chunks(8) {
        let read: Vec<_> = std::thread::scope(|scope| {
            let threads: Vec<_> =
                group.iter().map(|name| (name, scope.spawn(|| read_share(&connection, name)))).collect();
            threads.into_iter().map(|(name, t)| (name, t.join())).collect()
        });
        for (name, result) in read {
            let (volume, space, disk) = match result {
                Ok(Ok(share)) => share,
                // One share that cannot be entered does not hide the others.
                Ok(Err(e)) => {
                    log::info!("share {name}: {e}");
                    (None, None, None)
                }
                Err(_) => (None, None, None),
            };
            shares.push(Location {
                id: String::new(),
                kind: LocationKind::Smb,
                label: name.clone(),
                address: String::new(),
                fs_type: None,
                space,
                space_group: disk,
                read_only: false,
                trash: false,
            });
            if let Some(v) = volume {
                volumes.insert(name.clone(), v);
            }
        }
    }
    if !shares.is_empty() && volumes.is_empty() {
        return Err(Error::new(ErrorCode::AccessDenied, "every share is refused"));
    }
    group_by_disk(&mut shares);
    shares.sort_by_key(|s| s.label.to_lowercase());
    Ok(Opened { connection, volumes, shares })
}

type NamedVolume = (String, Arc<SmbVolume>);
type Share = (Option<Arc<SmbVolume>>, Option<Space>, Option<String>);

fn read_share(connection: &SmbServer, name: &str) -> Result<Share> {
    let volume = Arc::new(connection.volume(name)?);
    let space = volume.space().ok();
    let disk = volume.volume_identity();
    Ok((Some(volume), space, disk))
}

/// Gives the same group to the shares of a server that are on the same disk: those that say
/// so, and those with the same capacity and the same free space.
fn group_by_disk(shares: &mut [Location]) {
    for i in 0..shares.len() {
        let twin = (0..i).find(|&j| {
            let same_id = shares[i].space_group.is_some() && shares[i].space_group == shares[j].space_group;
            same_id || same_disk(shares[i].space, shares[j].space)
        });
        shares[i].space_group = match twin {
            Some(j) => shares[j].space_group.clone(),
            None => Some(shares[i].space_group.take().unwrap_or_else(|| shares[i].label.to_lowercase())),
        };
    }
}

/// Same capacity, and free spaces that differ by less than what can be written between two
/// questions.
pub fn same_disk(a: Option<Space>, b: Option<Space>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a.total == b.total && a.total > 0 && a.free.abs_diff(b.free) <= a.total / 1000)
}

fn new_view(
    id: &str,
    name: &str,
    address: &str,
    manual: bool,
    access: ServerAccess,
    username: Option<String>,
) -> Server {
    Server {
        id: id.to_owned(),
        name: name.to_owned(),
        address: address.to_owned(),
        manual,
        state: ServerState::Idle,
        access,
        username,
        seen_at: None,
        shares: Vec::new(),
        error: None,
    }
}

fn join_port(ip: &IpAddr, port: Option<u16>) -> String {
    match (ip, port.filter(|p| *p != 445)) {
        (IpAddr::V6(ip), Some(port)) => format!("[{ip}]:{port}"),
        (IpAddr::V6(ip), None) => format!("[{ip}]"),
        (ip, Some(port)) => format!("{ip}:{port}"),
        (ip, None) => ip.to_string(),
    }
}

fn share_id(server: &str, share: &str) -> String {
    format!("smb:{server}/{share}")
}

fn split_id(location: &str) -> Result<(&str, &str)> {
    location.strip_prefix("smb:").and_then(|s| s.split_once('/')).ok_or_else(|| unknown(location))
}

pub fn unknown(what: &str) -> Error {
    Error::new(ErrorCode::NotFound, "unknown location").at(what)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_of_one_disk_are_grouped() {
        let share = |label: &str, free, disk: Option<&str>| Location {
            id: String::new(),
            kind: LocationKind::Smb,
            label: label.into(),
            address: String::new(),
            fs_type: None,
            space: Some(Space { total: 1_000_000, free }),
            space_group: disk.map(Into::into),
            read_only: false,
            trash: false,
        };
        let mut s = [share("a", 500_000, None), share("b", 500_100, None), share("c", 100_000, None)];
        group_by_disk(&mut s);
        assert_eq!(s[0].space_group, s[1].space_group);
        assert_ne!(s[0].space_group, s[2].space_group);
    }
}
