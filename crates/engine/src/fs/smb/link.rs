//! The connection to a server: opening it, sharing it between threads, reopening it.
use super::{
    SmbCredentials, SmbLogin,
    error::{DEFERRED, from_smb},
    open, opened,
};
use crate::{Error, ErrorCode, Result};
use ::smb::{
    Connection, ConnectionConfig, FileAccessMask, FileCreateArgs, Guid, Session, Tree, UncPath, connection::SigningMode,
};
use futures_util::{FutureExt, TryFutureExt, future::select_ok};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant},
};
use tokio::{net::TcpStream, runtime::Runtime, time::timeout};

const CONNECT_LIMIT: Duration = Duration::from_secs(5);
pub(super) const REQUEST_LIMIT: Duration = Duration::from_secs(30);
/// Longer: the server may have gigabytes to put on a slow disk.
pub(super) const FLUSH_LIMIT: Duration = Duration::from_secs(120);
/// After this silence, the connection is checked before it is used: servers close idle
/// connections, and a computer that slept lost its own without knowing.
const IDLE: Duration = Duration::from_secs(10);

/// One runtime for all servers. The engine is synchronous and its callers may themselves be
/// threads of another runtime, where `block_on` panics: they wait on a channel instead.
fn runtime() -> Result<&'static Runtime> {
    static RUNTIME: OnceLock<std::result::Result<Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .thread_name("smb")
                .enable_all()
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| Error::new(ErrorCode::Io, format!("cannot start the network threads: {e}")))
}

/// Work given to the runtime.
pub(super) struct Pending<T>(mpsc::Receiver<Result<T>>);

pub(super) fn start<T: Send + 'static>(work: impl Future<Output = Result<T>> + Send + 'static) -> Result<Pending<T>> {
    let (tx, rx) = mpsc::sync_channel(1);
    runtime()?.spawn(async move { tx.send(work.await).ok() });
    Ok(Pending(rx))
}

impl<T> Pending<T> {
    pub fn wait(self) -> Result<T> {
        // The sender only disappears if the task panicked.
        self.0.recv().unwrap_or_else(|_| Err(Error::new(ErrorCode::Io, "internal error of the SMB client")))
    }
    pub fn wait_at_most(self, limit: Duration) {
        self.0.recv_timeout(limit).ok();
    }
}

pub(super) async fn within<T>(limit: Duration, work: impl Future<Output = Result<T>>) -> Result<T> {
    timeout(limit, work)
        .await
        .unwrap_or_else(|_| Err(Error::new(ErrorCode::Unreachable, format!("no answer within {} s", limit.as_secs()))))
}

/// Every request goes through here: none may wait for ever.
pub(super) async fn request<T>(work: impl Future<Output = ::smb::Result<T>>) -> Result<T> {
    within(REQUEST_LIMIT, work.map_err(from_smb)).await
}

/// An open and authenticated connection.
pub(super) struct Link {
    trees: tokio::sync::Mutex<HashMap<String, Arc<Tree>>>,
    session: Session,
    connection: Connection,
    guest: bool,
    host: String,
    lost: AtomicBool,
    last_answer: Mutex<Instant>,
}

impl Link {
    /// Remembers what a result says about the connection.
    pub fn observe<T>(&self, r: Result<T>) -> Result<T> {
        match &r {
            Err(e) if e.code == ErrorCode::Unreachable => self.lost.store(true, Relaxed),
            _ => *self.last_answer.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now(),
        }
        r
    }

    fn is_idle(&self) -> bool {
        self.last_answer.lock().unwrap_or_else(|e| e.into_inner()).elapsed() > IDLE
    }

    async fn tree(&self, share: &str) -> Result<Arc<Tree>> {
        let mut trees = self.trees.lock().await;
        if let Some(t) = trees.get(share) {
            return Ok(t.clone());
        }
        let unc = UncPath::new(&self.host).and_then(|u| u.with_share(share));
        let unc = unc.map_err(|e| Error::new(ErrorCode::InvalidName, e.to_string()))?;
        let tree = request(self.session.tree_connect(&unc)).await.map_err(|e| self.explain_guest(e))?;
        let tree = Arc::new(tree);
        trees.insert(share.to_owned(), tree.clone());
        Ok(tree)
    }

    fn explain_guest(&self, e: Error) -> Error {
        if self.guest && e.code == ErrorCode::AccessDenied {
            return Error::new(ErrorCode::AuthRequired, format!("not open to guests: {}", e.detail));
        }
        e
    }

    async fn answers(&self, share: &str) -> bool {
        let check = async {
            let tree = self.tree(share).await?;
            let args = FileCreateArgs::make_open_existing(FileAccessMask::new().with_file_read_attributes(true));
            let root = open(&tree, "", &args).await?;
            request(opened(&root).close()).await
        };
        self.observe(within(CONNECT_LIMIT, check).await).is_ok()
    }

    pub fn max_read(&self) -> u32 {
        self.connection.conn_info().map_or(0, |i| i.negotiation.max_read_size)
    }
    pub fn max_write(&self) -> u32 {
        self.connection.conn_info().map_or(0, |i| i.negotiation.max_write_size)
    }
}

/// A server and the way to log on to it. Reconnects when needed.
pub(super) struct Dialer {
    pub host: String,
    port: u16,
    login: SmbLogin,
    state: tokio::sync::Mutex<State>,
}

#[derive(Default)]
struct State {
    link: Option<Arc<Link>>,
    failure: Option<(Instant, Error)>,
}

impl Dialer {
    pub fn new(host: String, port: u16, login: SmbLogin) -> Self {
        Self { host, port, login, state: Default::default() }
    }

    pub async fn link(&self) -> Result<Arc<Link>> {
        let asked = Instant::now();
        let mut state = self.state.lock().await;
        if let Some(link) = state.link.as_ref().filter(|l| !l.lost.load(Relaxed)) {
            return Ok(link.clone());
        }
        if let Some((when, e)) = &state.failure {
            // Several threads waited for the same attempt: one is enough. And refused
            // credentials are never tried again, which could lock the account.
            if *when >= asked || e.code == ErrorCode::BadCredentials {
                return Err(e.clone());
            }
        }
        state.link = None;
        match self.dial().await {
            Ok(link) => {
                state.failure = None;
                Ok(state.link.insert(Arc::new(link)).clone())
            }
            Err(e) => {
                state.failure = Some((Instant::now(), e.clone()));
                Err(e)
            }
        }
    }

    /// Runs `work` on a share. `again`: `work` changes nothing, so it may run a second time
    /// after a new connection.
    pub async fn on_share<T, W, F>(&self, share: &str, again: bool, work: W) -> Result<T>
    where
        W: Fn(Arc<Link>, Arc<Tree>) -> F,
        F: Future<Output = Result<T>>,
    {
        let mut link = self.link().await?;
        if link.is_idle() && !link.answers(share).await {
            link.lost.store(true, Relaxed);
            link = self.link().await?;
        }
        let mut tries = 0;
        loop {
            let result = match link.tree(share).await {
                Ok(tree) => work(link.clone(), tree).await,
                Err(e) => Err(e),
            };
            match link.observe(result) {
                Err(e) if again && tries == 0 && e.code == ErrorCode::Unreachable => {
                    log::info!("connection to {} lost ({e}), connecting again", self.host);
                    link = self.link().await?;
                }
                // The answer comes from the cache of the server the next time.
                Err(e) if again && tries < 20 && e.detail == DEFERRED => {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                r => return r,
            }
            tries += 1;
        }
    }

    async fn dial(&self) -> Result<Link> {
        let address = within(CONNECT_LIMIT, self.address()).await?;
        let mut config = ConnectionConfig::default()
            .with_timeout(Some(FLUSH_LIMIT))
            .with_smb2_only_negotiate(true)
            .with_notifications(false)
            .with_credits_backlog(Some(512));
        // Guest sessions have no key to sign with.
        config.set_signing_mode(SigningMode::RequiredUnlessGuest);
        let connection = Connection::build(&self.host, address, Guid::generate(), config).map_err(from_smb)?;
        within(CONNECT_LIMIT, connection.connect().map_err(from_smb)).await.map_err(|e| match e.code {
            // The machine is there, but only knows SMB 1.
            ErrorCode::Unsupported => e,
            _ => Error::new(ErrorCode::Unreachable, e.detail),
        })?;
        let guest = matches!(self.login, SmbLogin::Guest);
        let (user, password) = match &self.login {
            SmbLogin::Guest => ("/GUEST", ""),
            SmbLogin::User(c) => (c.username.as_str(), c.password()),
        };
        if user.is_empty() {
            return Err(Error::new(ErrorCode::BadCredentials, "empty user name"));
        }
        let identity = sspi::AuthIdentity {
            username: sspi::Username::parse(user)
                .map_err(|e| Error::new(ErrorCode::BadCredentials, format!("malformed user name: {e}")))?,
            password: password.to_owned().into(),
        };
        let session = within(
            REQUEST_LIMIT,
            connection.authenticate(identity).map_err(|e| if guest { guest_refused(e) } else { user_refused(e) }),
        )
        .await?;
        Ok(Link {
            trees: Default::default(),
            session,
            connection,
            guest,
            host: self.host.clone(),
            lost: AtomicBool::new(false),
            last_answer: Mutex::new(Instant::now()),
        })
    }

    async fn address(&self) -> Result<SocketAddr> {
        let unknown = |e: String| Error::new(ErrorCode::Unreachable, format!("cannot find {}: {e}", self.host));
        let found: Vec<_> = tokio::net::lookup_host((self.host.as_str(), self.port))
            .await
            .map_err(|e| unknown(e.to_string()))?
            .collect();
        match found[..] {
            [] => Err(unknown("no address".into())),
            [one] => Ok(one),
            // A name with IPv6 and IPv4 addresses, not all of them reachable.
            _ => {
                let attempts = found.iter().map(|a| TcpStream::connect(*a).map_ok(|_| *a).boxed());
                select_ok(attempts).await.map(|(a, _)| a).map_err(|e| Error::new(ErrorCode::Unreachable, e.to_string()))
            }
        }
    }
}

impl Drop for Dialer {
    fn drop(&mut self) {
        // Leaving the shares and logging off are done by tasks: they need the runtime.
        if let Some(link) = self.state.get_mut().link.take() {
            start(async move {
                drop(link);
                Ok(())
            })
            .ok();
        }
    }
}

fn user_refused(e: ::smb::Error) -> Error {
    let text = e.to_string();
    // The server took an unknown user for a guest.
    if text.contains("before SSPI authentication completed") {
        return Error::new(ErrorCode::BadCredentials, "unknown user name: the server only offers guest access");
    }
    if matches!(e, ::smb::Error::SspiError(_)) {
        return Error::new(ErrorCode::BadCredentials, text);
    }
    from_smb(e)
}

fn guest_refused(e: ::smb::Error) -> Error {
    use ::smb::Error as E;
    let policy = matches!(e, E::SspiError(_) | E::SecurityPolicy(_) | E::InvalidState(_));
    let e = from_smb(e);
    if policy || matches!(e.code, ErrorCode::BadCredentials | ErrorCode::AccessDenied) {
        return Error::new(ErrorCode::AuthRequired, format!("no guest access: {}", e.detail));
    }
    e
}

impl SmbCredentials {
    pub fn new(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self { username: username.into(), password: password.into().into() }
    }
    pub fn password(&self) -> &str {
        &self.password
    }
}
