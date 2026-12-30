use serde::Serialize;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Stable identifier of an error. The interface translates it; `detail` is for the
/// "technical details" line and the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    NotFound,
    AlreadyExists,
    AccessDenied,
    /// The server wants a user name and a password, and none is known.
    AuthRequired,
    /// The server refused the user name or the password.
    BadCredentials,
    /// The machine does not answer (switched off, wrong address, network down).
    Unreachable,
    NoSpace,
    ReadOnly,
    InvalidName,
    NotEmpty,
    /// Copy or move of a folder into itself.
    IntoItself,
    Cancelled,
    Unsupported,
    /// This item cannot go to the trash. It can still be deleted permanently.
    NoTrash,
    /// The source changed since the archive was made: nothing was deleted.
    SourceChanged,
    /// The deletion of an archived source stopped after it began. What was deleted is in the
    /// archive, and the deletion can be started again.
    PartlyDeleted,
    /// Same, and something in what remains is new or changed: it has to go first.
    PartlyDeletedChanged,
    /// The archive read back differs from the source.
    VerificationFailed,
    /// The two paths lead to one and the same file: it is not a copy.
    SameFile,
    /// Not the same any more as when duplicates were searched: left in place.
    FileChanged,
    /// The copy that was to be kept is gone, or its content is different: this one was left.
    NoOtherCopy,
    /// Something else has to end first.
    Busy,
    /// A new version that does not carry the right signature: it was not installed.
    UpdateRefused,
    /// No system keyring: passwords only live until the application closes.
    KeyringUnavailable,
    Io,
}

/// Never put a password in `detail`.
#[derive(Debug, Clone, thiserror::Error, Serialize)]
#[error("{code:?}: {detail}{}", path.as_deref().map(|p| format!(" ({p})")).unwrap_or_default())]
pub struct Error {
    pub code: ErrorCode,
    pub detail: String,
    pub path: Option<String>,
}

impl Error {
    pub fn new(code: ErrorCode, detail: impl Into<String>) -> Self {
        Self { code, detail: detail.into(), path: None }
    }
    pub fn at(mut self, path: impl ToString) -> Self {
        self.path.get_or_insert_with(|| path.to_string());
        self
    }
    pub fn cancelled() -> Self {
        Self::new(ErrorCode::Cancelled, "cancelled")
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        use std::io::ErrorKind as K;
        // An engine error that travelled through std::io (streams) keeps its code.
        if let Some(inner) = e.get_ref().and_then(|i| i.downcast_ref::<Error>()) {
            return inner.clone();
        }
        let code = match e.kind() {
            K::NotFound => ErrorCode::NotFound,
            K::AlreadyExists => ErrorCode::AlreadyExists,
            K::PermissionDenied => ErrorCode::AccessDenied,
            K::StorageFull | K::QuotaExceeded => ErrorCode::NoSpace,
            K::ReadOnlyFilesystem => ErrorCode::ReadOnly,
            K::DirectoryNotEmpty => ErrorCode::NotEmpty,
            K::InvalidFilename => ErrorCode::InvalidName,
            K::ConnectionRefused
            | K::ConnectionReset
            | K::ConnectionAborted
            | K::HostUnreachable
            | K::NetworkUnreachable
            | K::NetworkDown
            | K::TimedOut
            | K::NotConnected
            | K::BrokenPipe
            | K::StaleNetworkFileHandle => ErrorCode::Unreachable,
            _ => ErrorCode::Io,
        };
        Self::new(code, e.to_string())
    }
}

impl From<Error> for std::io::Error {
    fn from(e: Error) -> Self {
        std::io::Error::other(e)
    }
}
