//! Passwords in the system keyring: Secret Service on Linux, Credential Manager on Windows.
//!
//! User name and password are stored together, as JSON, so that saving is a single write.
use crate::{Error, ErrorCode, Result};
use serde::{Deserialize, Serialize};
use std::{
    sync::mpsc::{RecvTimeoutError, channel},
    thread,
    time::Duration,
};
use zeroize::{Zeroize, Zeroizing};

/// For the keyring to answer at all.
const CONNECT_LIMIT: Duration = Duration::from_secs(3);
/// Once it answered: it may be asking the user to unlock it.
const UNLOCK_LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct StoredCredentials {
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for StoredCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StoredCredentials(redacted)")
    }
}

impl Drop for StoredCredentials {
    fn drop(&mut self) {
        self.username.zeroize();
        self.password.zeroize();
    }
}

#[derive(Serialize)]
struct WireRef<'a> {
    username: &'a str,
    password: &'a str,
}

#[derive(Deserialize)]
struct Wire {
    username: String,
    password: String,
}

type Secret = Zeroizing<Vec<u8>>;

enum Operation {
    Load,
    Save(Secret),
    Delete,
}

/// Where a secret is in the keyring.
struct Place {
    service: String,
    server: String,
}

impl Place {
    /// What the user sees in the keyring application.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn label(&self) -> String {
        format!("{}: \\\\{}", self.service, self.server)
    }
}

/// Every call may block, up to a minute if the user has to unlock the keyring: not for the
/// interface thread.
pub struct CredentialStore {
    service: String,
}

impl CredentialStore {
    /// `service` is the application name, visible to the user in the keyring.
    pub fn new(service: &str) -> Self {
        Self { service: service.into() }
    }

    pub fn load(&self, server_id: &str) -> Result<Option<StoredCredentials>> {
        let Some(secret) = self.run(server_id, Operation::Load)? else { return Ok(None) };
        // The parser error may quote the content: it stays out of the message.
        let wire: Wire = serde_json::from_slice(&secret)
            .map_err(|_| Error::new(ErrorCode::Io, "unexpected content in the keyring").at(server_id))?;
        Ok(Some(StoredCredentials { username: wire.username, password: wire.password }))
    }

    pub fn save(&self, server_id: &str, credentials: &StoredCredentials) -> Result<()> {
        let (username, password) = (&*credentials.username, &*credentials.password);
        // Large enough for the worst escaping: a buffer that grows leaves copies in memory.
        let mut json: Secret = Zeroizing::new(Vec::with_capacity(6 * (username.len() + password.len()) + 64));
        serde_json::to_writer(&mut *json, &WireRef { username, password })
            .map_err(|_| Error::new(ErrorCode::Io, "credentials cannot be encoded"))?;
        self.run(server_id, Operation::Save(json)).map(drop)
    }

    pub fn delete(&self, server_id: &str) -> Result<()> {
        self.run(server_id, Operation::Delete).map(drop)
    }

    /// In a thread of its own: a keyring that hangs is left behind, and its asynchronous
    /// code never meets the caller's runtime.
    fn run(&self, server_id: &str, operation: Operation) -> Result<Option<Secret>> {
        enum Step {
            Connected,
            Finished(Result<Option<Secret>>),
        }
        let place = Place { service: self.service.clone(), server: server_id.to_lowercase() };
        let (sender, receiver) = channel();
        thread::Builder::new().name("keyring".into()).spawn(move || {
            let connected = || drop(sender.send(Step::Connected));
            let result = system::perform(&place, operation, &connected);
            let _ = sender.send(Step::Finished(result));
        })?;
        let mut limit = CONNECT_LIMIT;
        loop {
            match receiver.recv_timeout(limit) {
                Ok(Step::Connected) => limit = UNLOCK_LIMIT,
                Ok(Step::Finished(result)) => return result,
                Err(RecvTimeoutError::Timeout) => return Err(unavailable("the keyring does not answer")),
                Err(RecvTimeoutError::Disconnected) => return Err(unavailable("the keyring access failed")),
            }
        }
    }
}

fn unavailable(detail: impl ToString) -> Error {
    Error::new(ErrorCode::KeyringUnavailable, detail.to_string())
}

#[cfg(target_os = "linux")]
mod system {
    use super::*;
    use secret_service::{EncryptionType, SecretService};
    use std::collections::HashMap;

    /// Everything happens inside one `block_on`: with the `tokio` feature of zbus, which any
    /// crate of the application may turn on, a connection only lives while one is running.
    pub fn perform(place: &Place, operation: Operation, connected: &dyn Fn()) -> Result<Option<Secret>> {
        zbus::block_on(talk(place, operation, connected)).map_err(|e| match e {
            secret_service::Error::NoResult => unavailable("there is no default keyring"),
            e => unavailable(e),
        })
    }

    async fn talk(
        place: &Place,
        operation: Operation,
        connected: &dyn Fn(),
    ) -> Result<Option<Secret>, secret_service::Error> {
        let keyring = SecretService::connect(EncryptionType::Dh).await?;
        connected();
        let attributes = HashMap::from([("service", place.service.as_str()), ("server", place.server.as_str())]);
        if let Operation::Save(secret) = operation {
            let collection = keyring.get_default_collection().await?;
            if collection.is_locked().await? {
                collection.unlock().await?;
            }
            collection.create_item(&place.label(), attributes, &secret, true, "text/plain").await?;
            return Ok(None);
        }
        let found = keyring.search_items(attributes).await?;
        if !found.locked.is_empty() {
            keyring.unlock_all(&found.locked.iter().collect::<Vec<_>>()).await?;
        }
        for item in found.unlocked.iter().chain(&found.locked) {
            match operation {
                Operation::Delete => item.delete().await?,
                _ => return item.get_secret().await.map(|secret| Some(Zeroizing::new(secret))),
            }
        }
        Ok(None)
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use keyring_core::{Error as KeyringError, api::CredentialStoreApi};
    use std::collections::HashMap;
    use windows_native_keyring_store::Store;

    pub fn perform(place: &Place, operation: Operation, connected: &dyn Fn()) -> Result<Option<Secret>> {
        connected();
        // Named prefix + user + divider + service + suffix, which gives the same text as
        // `Place::label`, with `\\server` in the user column.
        let store = Store {
            id: String::new(),
            delimiters: [format!("{}: ", place.service), String::new(), String::new()],
            service_no_divider: false,
        };
        // "Local": the password stays on this computer instead of following a roaming profile.
        let entry = store
            .build("", &format!("\\\\{}", place.server), Some(&HashMap::from([("persistence", "Local")])))
            .map_err(convert)?;
        let result = match operation {
            Operation::Load => entry.get_secret().map(|secret| Some(Zeroizing::new(secret))),
            Operation::Save(secret) => entry.set_secret(&secret).map(|()| None),
            Operation::Delete => entry.delete_credential().map(|()| None),
        };
        match result {
            Err(KeyringError::NoEntry) => Ok(None),
            other => other.map_err(convert),
        }
    }

    fn convert(e: KeyringError) -> Error {
        match e {
            KeyringError::TooLong(..) => Error::new(ErrorCode::Unsupported, "too long for the Credential Manager"),
            e => unavailable(e),
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod system {
    use super::*;

    pub fn perform(_: &Place, _: Operation, _: &dyn Fn()) -> Result<Option<Secret>> {
        Err(unavailable("not supported on this system"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ARPENT_TEST_KEYRING=present` or `absent` tells what the session offers; without it,
    /// the test must not touch the keyring of whoever runs it.
    #[test]
    fn system_keyring() {
        let store = CredentialStore::new("Arpent test");
        let start = std::time::Instant::now();
        match std::env::var("ARPENT_TEST_KEYRING").as_deref() {
            Ok("present") => {
                let saved = StoredCredentials { username: "DOM\\Zoé".into(), password: "p\"\\\n é€".into() };
                assert!(!format!("{saved:?}").contains("Zo"));
                store.delete("Server:4445").unwrap();
                assert!(store.load("server:4445").unwrap().is_none());
                store
                    .save("Server:4445", &StoredCredentials { username: "old".into(), password: "old".into() })
                    .unwrap();
                store.save("server:4445", &saved).unwrap();
                let read = store.load("SERVER:4445").unwrap().unwrap();
                assert_eq!((&read.username, &read.password), (&saved.username, &saved.password));
                if std::env::var_os("ARPENT_TEST_KEYRING_KEEP").is_none() {
                    store.delete("server:4445").unwrap();
                    assert!(store.load("server:4445").unwrap().is_none());
                }
            }
            Ok("absent") => {
                let error = store.load("server").unwrap_err();
                assert_eq!(error.code, ErrorCode::KeyringUnavailable);
                assert!(start.elapsed() < Duration::from_secs(4));
                eprintln!("{error} after {:?}", start.elapsed());
            }
            _ => {}
        }
    }
}
