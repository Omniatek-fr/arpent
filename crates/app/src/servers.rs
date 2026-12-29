//! The SMB servers: known, found on the network, connected.
//!
//! Locks are taken in this order: `Slot::turn`, then `publishing` or `stored`, then `slots`.
//! Nothing waits for the network, the keyring or the interface while `slots` is held.
use crate::core::lock;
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
    /// Where discovery last saw this name, when it is not the address in use.
    ///
    /// Anybody on the network can announce any name. A password only goes to the address it
    /// was typed for: to go to this one, the user must have seen it. See
    /// [`Credentials::address`].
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
    /// The other address where this name was announced, shown once the connection is lost.
    announced: Option<String>,
    connection: Option<SmbServer>,
    volumes: HashMap<String, Arc<SmbVolume>>,
    /// Kept for the reconnections of this session when the user did not want it saved.
    session: Option<StoredCredentials>,
    /// Changes with each new connection or address: an attempt that began before says
    /// nothing any more about this server.
    generation: u64,
    /// Held by an attempt without typed credentials: one at a time is enough.
    turn: Arc<Mutex<()>>,
}

/// What an attempt to connect starts from.
struct Attempt {
    view: Server,
    session: Option<StoredCredentials>,
    generation: u64,
    address: String,
    typed: bool,
}

struct SignedIn {
    opened: Opened,
    access: ServerAccess,
    username: Option<String>,
    session: Option<StoredCredentials>,
    not_saved: Option<Error>,
}

struct Refused {
    error: Error,
    /// The account itself was not refused: it is tried again the next time.
    keep_account: bool,
}

impl From<Error> for Refused {
    fn from(error: Error) -> Self {
        Self { error, keep_account: false }
    }
}

pub struct Servers {
    slots: Mutex<BTreeMap<String, Slot>>,
    stored: Mutex<Stored>,
    store: Store,
    keyring: CredentialStore,
    /// The shares as they were last seen, to show a server that is off.
    shares_file: PathBuf,
    /// Held while emitting, so that the interface never receives an older list after a newer.
    publishing: Mutex<()>,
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
        Self {
            slots: Mutex::new(slots),
            stored: Mutex::new(stored),
            store,
            keyring,
            shares_file,
            publishing: Mutex::default(),
            emit: Box::new(emit),
        }
    }

    fn slots(&self) -> MutexGuard<'_, BTreeMap<String, Slot>> {
        lock(&self.slots)
    }

    fn stored(&self) -> MutexGuard<'_, Stored> {
        lock(&self.stored)
    }

    pub fn list(&self) -> Vec<Server> {
        self.slots().values().map(|s| s.view.clone()).collect()
    }

    /// Whether the server of this share was not forgotten.
    pub fn knows(&self, location: &str) -> bool {
        server_of(location).is_some_and(|id| self.slots().contains_key(id))
    }

    fn publish(&self) {
        let _order = lock(&self.publishing);
        (self.emit)(self.list());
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

    /// Writes what is known of a server, unless it was forgotten meanwhile.
    fn remember(&self, id: &str) {
        let mut stored = self.stored();
        let Ok(view) = self.view(id) else { return };
        // The keyring did not open this time: it still holds the password saved before.
        let kept = view.error.as_ref().filter(|e| e.code == ErrorCode::KeyringUnavailable);
        let kept = kept.and_then(|_| stored.servers.iter().find(|s| s.id == id)?.username.clone());
        let saved = SavedServer {
            guest: view.access == ServerAccess::Guest,
            username: if view.access == ServerAccess::Saved { view.username } else { kept },
            id: view.id,
            name: view.name,
            address: view.address,
            manual: view.manual,
        };
        match stored.servers.iter_mut().find(|s| s.id == saved.id) {
            Some(s) => *s = saved,
            None => stored.servers.push(saved),
        }
        if let Err(e) = self.store.save(&stored) {
            log::error!("settings could not be saved: {e}");
        }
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

    pub fn found(&self, found: FoundServer) {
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
                    slot.announced = moved.then_some(address);
                    // The address in use is the right one as long as it answers.
                    let seen_at = slot.announced.clone().filter(|_| slot.connection.is_none());
                    // It answers again.
                    let is_back = slot.view.state == ServerState::Offline;
                    if is_back {
                        slot.view.state = ServerState::Idle;
                        slot.view.error = None;
                    } else if slot.view.seen_at == seen_at {
                        return;
                    }
                    slot.view.seen_at = seen_at;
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
        // Such a text says where to go. A machine that announces it as its name is not there.
        let is_exact = host.contains(':') || (host.contains('.') && !host.to_lowercase().ends_with(".local"));
        let key = {
            let mut slots = self.slots();
            let there = slots.iter().find(|(_, s)| s.view.address.eq_ignore_ascii_case(&address));
            let key = there.map_or(id, |(key, _)| key.clone());
            let slot = slots
                .entry(key.clone())
                .or_insert_with(|| Slot::new(new_view(&key, &host, &address, true, ServerAccess::Unknown, None)));
            if is_exact && !slot.view.address.eq_ignore_ascii_case(&address) {
                slot.move_to(address);
            } else if slot.view.address.eq_ignore_ascii_case(&address) {
                slot.view.seen_at = None;
                slot.announced = None;
            }
            slot.view.manual = true;
            key
        };
        // The outcome is in the state of the server: a server that is off is added too.
        if let Err(e) = self.connect(&key, None) {
            log::info!("{key}: {e}");
        }
        self.remember(&key);
        self.view(&key)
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
        let (turn, waiting) = {
            let slots = self.slots();
            let slot = slots.get(id).ok_or_else(|| unknown(id))?;
            (slot.turn.clone(), slot.view.state == ServerState::Connecting)
        };
        // Typed credentials do not wait: the other attempt can last as long as the keyring
        // asks to be unlocked.
        let _turn = typed.is_none().then(|| lock(&turn));
        let mut attempt = {
            let mut slots = self.slots();
            let slot = slots.get_mut(id).ok_or_else(|| unknown(id))?;
            if typed.is_none() {
                if slot.connection.is_some() {
                    return Ok(slot.view.clone());
                }
                // The attempt that this one waited for answers for both.
                if let Some(e) = &slot.view.error
                    && waiting
                    && slot.view.state != ServerState::Connecting
                {
                    return Err(e.clone());
                }
            }
            let attempt = Attempt {
                view: slot.view.clone(),
                session: slot.session.clone(),
                generation: slot.generation,
                address: slot.view.address.clone(),
                typed: typed.is_some(),
            };
            slot.view.state = ServerState::Connecting;
            slot.view.error = None;
            attempt
        };
        self.publish();
        if let Some(seen) = &attempt.view.seen_at {
            let goes_there = match &typed {
                Some(c) => c.address.as_ref() == Some(seen),
                None => !attempt.has_account() && !answers(&attempt.address),
            };
            if goes_there {
                attempt.address = seen.clone();
            }
        }
        let result = self.sign_in(id, &attempt, typed);
        let result = self.conclude(id, attempt, result);
        self.publish();
        result?;
        self.remember(id);
        self.view(id)
    }

    fn sign_in(&self, id: &str, attempt: &Attempt, typed: Option<Credentials>) -> Result<SignedIn, Refused> {
        let name = &attempt.view.name;
        let is_saved = !attempt.typed && attempt.view.access == ServerAccess::Saved;
        let remember = typed.as_ref().is_some_and(|c| c.remember);
        let credentials = match typed {
            Some(c) => Some(StoredCredentials { username: c.username, password: c.password }),
            None if attempt.session.is_some() => attempt.session.clone(),
            // Without the keyring, the password has to be typed. Going on as a guest would
            // make the application forget the account.
            None if is_saved => match self.keyring.load(id) {
                Ok(Some(c)) => Some(c),
                Ok(None) => return Err(Error::new(ErrorCode::AuthRequired, "no saved password").at(name).into()),
                Err(e) => {
                    let keep_account = e.code == ErrorCode::KeyringUnavailable;
                    return Err(Refused {
                        error: Error::new(ErrorCode::AuthRequired, e.detail).at(name),
                        keep_account,
                    });
                }
            },
            None => None,
        };
        let login = match &credentials {
            Some(c) => SmbLogin::User(SmbCredentials::new(c.username.clone(), c.password.clone())),
            None => SmbLogin::Guest,
        };
        let opened = open(&attempt.address, login).map_err(|e| match (e.code, &attempt.view.seen_at) {
            // Only the user can allow the new address.
            (ErrorCode::Unreachable, Some(seen)) if !attempt.typed && attempt.has_account() => {
                let error = Error::new(ErrorCode::AuthRequired, format!("{name} is now at {seen}"));
                Refused { error, keep_account: true }
            }
            // `Io`: Windows answers "invalid parameter" to a guest it does not want.
            (ErrorCode::BadCredentials | ErrorCode::AccessDenied | ErrorCode::Io, _) if credentials.is_none() => {
                Error::new(ErrorCode::AuthRequired, e.detail).at(name).into()
            }
            _ => e.into(),
        })?;
        let mut access = match &credentials {
            None => ServerAccess::Guest,
            Some(_) if is_saved => ServerAccess::Saved,
            Some(_) => ServerAccess::Session,
        };
        let mut not_saved = None;
        // The user does not want this account to be remembered any more.
        if attempt.typed
            && !remember
            && self.stored().servers.iter().any(|s| s.id == id && s.username.is_some())
            && let Err(e) = self.keyring.delete(id)
        {
            log::warn!("the saved password stays in the keyring: {e}");
        }
        if let Some(c) = credentials.as_ref().filter(|_| remember) {
            match self.keyring.save(id, c) {
                Ok(()) => access = ServerAccess::Saved,
                Err(e) => not_saved = Some(e),
            }
            // `forget` removes the server first, then the password.
            if self.view(id).is_err()
                && let Err(e) = self.keyring.delete(id)
            {
                log::error!("the password of a forgotten server stays in the keyring: {e}");
            }
        }
        let username = credentials.as_ref().map(|c| c.username.clone());
        let session = credentials.filter(|_| access == ServerAccess::Session);
        Ok(SignedIn { opened, access, username, session, not_saved })
    }

    /// Gives its new state to the server.
    fn conclude(&self, id: &str, attempt: Attempt, result: Result<SignedIn, Refused>) -> Result<()> {
        let mut slots = self.slots();
        let slot = slots.get_mut(id).ok_or_else(|| unknown(id))?;
        let is_late = slot.generation != attempt.generation;
        match result {
            // What the user typed wins over an attempt that nobody asked for.
            Ok(_) if is_late && !attempt.typed => Ok(()),
            Ok(SignedIn { opened, access, username, session, not_saved }) => {
                let mut shares = opened.shares;
                for share in &mut shares {
                    share.id = share_id(id, &share.label);
                    share.address = format!(r"\\{}\{}", slot.view.name, share.label);
                    share.space_group = share.space_group.take().map(|g| format!("smb:{id}:{g}"));
                }
                slot.view.address = attempt.address;
                slot.view.seen_at = None;
                slot.announced = None;
                slot.view.state = ServerState::Connected;
                slot.view.access = access;
                slot.view.username = username;
                slot.view.shares = shares;
                slot.view.error = not_saved;
                slot.connection = Some(opened.connection);
                slot.volumes = opened.volumes;
                slot.session = session;
                slot.generation += 1;
                Ok(())
            }
            Err(_) if is_late && !attempt.typed && slot.connection.is_some() => Ok(()),
            Err(Refused { error, .. }) if is_late => Err(error),
            Err(Refused { error, keep_account }) => {
                let is_off = error.code == ErrorCode::Unreachable;
                // A typing error says nothing about the connection that works.
                let still_works =
                    attempt.typed && slot.connection.is_some() && !(is_off && attempt.address == slot.view.address);
                if still_works {
                    slot.view.state = ServerState::Connected;
                    slot.view.error = attempt.view.error;
                    return Err(error);
                }
                slot.disconnect(if is_off { ServerState::Offline } else { ServerState::Idle }, &error);
                let refused = matches!(error.code, ErrorCode::AuthRequired | ErrorCode::BadCredentials);
                if refused && !keep_account && !attempt.typed {
                    slot.session = None;
                    slot.view.access = ServerAccess::Required;
                }
                Err(error)
            }
        }
    }

    /// Opens a share, connecting to its server if that needs no question.
    pub fn volume(&self, location: &str) -> Result<Arc<dyn Volume>> {
        let (id, share) = split_id(location)?;
        for attempt in 0..2 {
            let (connection, generation) = {
                let slots = self.slots();
                let slot = slots.get(id).ok_or_else(|| unknown(id))?;
                if let Some(v) = slot.volumes.get(share) {
                    return Ok(v.clone());
                }
                (slot.connection.clone(), slot.generation)
            };
            if let Some(connection) = connection {
                let volume = connection.volume(share).inspect_err(|e| {
                    if is_dead(e) {
                        self.went_off(id, e, |slot| slot.generation == generation);
                    }
                })?;
                let volume = Arc::new(volume);
                if let Some(slot) = self.slots().get_mut(id).filter(|s| s.generation == generation) {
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

    /// To call when `volume`, obtained for this location, cannot reach its server although it
    /// tried to connect again: the server is off, or has another address.
    pub fn lost(&self, location: &str, volume: &Arc<dyn Volume>, e: &Error) {
        let Ok((id, share)) = split_id(location) else { return };
        self.went_off(id, e, |slot| {
            slot.volumes.get(share).is_some_and(|v| std::ptr::addr_eq(Arc::as_ptr(v), Arc::as_ptr(volume)))
        });
    }

    fn went_off(&self, id: &str, e: &Error, is_current: impl FnOnce(&Slot) -> bool) {
        let state = if e.code == ErrorCode::Unreachable { ServerState::Offline } else { ServerState::Idle };
        match self.slots().get_mut(id) {
            Some(slot) if slot.connection.is_some() && is_current(slot) => slot.disconnect(state, e),
            _ => return,
        }
        self.publish();
    }

    /// Reads the capacities again, after something changed.
    pub fn refresh_spaces(&self) {
        let servers: Vec<(String, u64, Vec<NamedVolume>)> = self
            .slots()
            .iter()
            .filter(|(_, s)| s.connection.is_some())
            .map(|(id, s)| (id.clone(), s.generation, s.volumes.iter().map(|(n, v)| (n.clone(), v.clone())).collect()))
            .collect();
        std::thread::scope(|scope| {
            for (id, generation, volumes) in &servers {
                scope.spawn(move || {
                    let mut spaces: HashMap<&str, Space> = HashMap::new();
                    for (name, volume) in volumes {
                        match volume.space() {
                            Ok(space) => drop(spaces.insert(name, space)),
                            Err(e) if e.code == ErrorCode::Unreachable => {
                                return self.went_off(id, &e, |slot| slot.generation == *generation);
                            }
                            Err(e) => log::info!("{id}/{name}: {e}"),
                        }
                    }
                    if let Some(slot) = self.slots().get_mut(id) {
                        for share in &mut slot.view.shares {
                            if let Some(space) = spaces.get(share.label.as_str()) {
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

impl Attempt {
    /// Somebody signed in to this server, or has to: nothing must go to another address
    /// without a question, not even as a guest.
    fn has_account(&self) -> bool {
        self.session.is_some()
            || matches!(self.view.access, ServerAccess::Saved | ServerAccess::Session | ServerAccess::Required)
    }
}

impl Slot {
    fn new(view: Server) -> Self {
        Self {
            view,
            announced: None,
            connection: None,
            volumes: HashMap::new(),
            session: None,
            generation: 0,
            turn: Arc::default(),
        }
    }

    fn disconnect(&mut self, state: ServerState, e: &Error) {
        self.view.state = state;
        self.view.error = Some(e.clone());
        self.view.seen_at = self.announced.clone();
        self.connection = None;
        self.volumes.clear();
    }

    /// Another machine: nothing known about the previous one applies to it.
    fn move_to(&mut self, address: String) {
        let old = &self.view;
        let view = new_view(&old.id, &old.name, &address, old.manual, ServerAccess::Unknown, None);
        *self = Self { generation: self.generation + 1, turn: self.turn.clone(), ..Self::new(view) };
    }
}

/// Whether this error means that a connection is of no use any more. The account can be
/// refused when the connection is made again: the engine then never tries it a second time.
pub fn is_dead(e: &Error) -> bool {
    matches!(e.code, ErrorCode::Unreachable | ErrorCode::BadCredentials)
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
    // From the end: the name that a server announces can contain a `/`, that of a share cannot.
    location.strip_prefix("smb:").and_then(|s| s.rsplit_once('/')).ok_or_else(|| unknown(location))
}

/// The server of a share. `None` for a local disk.
pub fn server_of(location: &str) -> Option<&str> {
    split_id(location).ok().map(|(server, _)| server)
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
