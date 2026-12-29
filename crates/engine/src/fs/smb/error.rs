//! From the errors of the `smb` crate to those of the engine.
use crate::{Error, ErrorCode};
use ::smb::{Error as SmbError, transport::TransportError};

/// The `smb` crate refuses the answers that a server postpones ("async" in the protocol)
/// for the requests where it does not expect them. The request itself goes on.
pub(super) const DEFERRED: &str = "the server postponed its answer";

pub(super) const CANNOT_DELETE: u32 = 0xC000_0121;

pub(super) fn status(e: &SmbError) -> Option<u32> {
    match e {
        SmbError::ReceivedErrorMessage(s, _) | SmbError::UnexpectedMessageStatus(s) => Some(*s),
        _ => None,
    }
}

pub(super) fn from_smb(e: SmbError) -> Error {
    if let Some(s) = status(&e) {
        return from_status(s);
    }
    let code = match &e {
        SmbError::IoError(_) => {
            let SmbError::IoError(io) = e else { return Error::new(ErrorCode::Io, "") };
            return from_io(io);
        }
        SmbError::ConnectionStopped
        | SmbError::OperationTimeout(..)
        | SmbError::SecurityViolation(_)
        | SmbError::TransportError(
            TransportError::NotConnected | TransportError::ConnectTimeout(_) | TransportError::ReadTimeout(_),
        ) => ErrorCode::Unreachable,
        SmbError::TransportError(TransportError::IoError(io)) => Error::from(std::io::Error::from(io.kind())).code,
        SmbError::MissingPermissions(_) => ErrorCode::AccessDenied,
        SmbError::NegotiationError(_)
        | SmbError::UnsupportedOperation(_)
        | SmbError::UnsupportedAuthenticationMechanism(_)
        | SmbError::SecurityPolicy(_) => ErrorCode::Unsupported,
        SmbError::InvalidArgument(m) if m.starts_with("Async command is not allowed") => {
            return Error::new(ErrorCode::Io, DEFERRED);
        }
        _ => ErrorCode::Io,
    };
    Error::new(code, e.to_string())
}

/// `File::write_block_zc` and `File::flush` only keep the text of the SMB error.
pub(super) fn from_io(e: std::io::Error) -> Error {
    if e.get_ref().is_some_and(|i| i.is::<SmbError>()) {
        return match e.into_inner().map(|i| i.downcast::<SmbError>()) {
            Some(Ok(smb)) => from_smb(*smb),
            Some(Err(other)) => Error::new(ErrorCode::Io, other.to_string()),
            None => Error::new(ErrorCode::Io, "unknown error"),
        };
    }
    let text = e.to_string();
    if let Some(s) = text.contains("status: ").then(|| status_in_text(&text)).flatten() {
        return from_status(s);
    }
    if text == SmbError::ConnectionStopped.to_string() || text.starts_with("Operation timed out") {
        return Error::new(ErrorCode::Unreachable, text);
    }
    Error::from(e)
}

fn status_in_text(text: &str) -> Option<u32> {
    let hex = text.rsplit_once("0x")?.1;
    let end = hex.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(hex.len());
    u32::from_str_radix(&hex[..end], 16).ok()
}

/// NT status codes: [MS-ERREF] 2.3.1.
pub(super) fn from_status(status: u32) -> Error {
    use ErrorCode::*;
    let (code, what) = match status {
        0xC000_006D => (BadCredentials, "unknown user name or wrong password"),
        0xC000_0064 => (BadCredentials, "unknown user name"),
        0xC000_006A => (BadCredentials, "wrong password"),
        0xC000_006E => (BadCredentials, "account restriction, for instance an empty password"),
        0xC000_006F => (BadCredentials, "logon not allowed at this hour"),
        0xC000_0070 => (BadCredentials, "logon not allowed from this computer"),
        0xC000_0071 => (BadCredentials, "password expired"),
        0xC000_0072 => (BadCredentials, "account disabled"),
        0xC000_015B => (BadCredentials, "account not allowed to log on over the network"),
        0xC000_0193 => (BadCredentials, "account expired"),
        0xC000_0224 => (BadCredentials, "the password must be changed first"),
        0xC000_0234 => (BadCredentials, "account locked after too many attempts"),

        0xC000_000F | 0xC000_0034 => (NotFound, "no such file or folder"),
        0xC000_003A => (NotFound, "no such parent folder"),
        0xC000_00CC => (NotFound, "no such share"),
        0xC000_0035 => (AlreadyExists, "the name is already taken"),

        0xC000_0022 | 0xC000_0061 | 0xC000_00CA => (AccessDenied, "access denied by the server"),
        0xC000_0043 => (AccessDenied, "in use by another program or computer"),
        0xC000_0054 => (AccessDenied, "locked by another program or computer"),
        0xC000_0056 => (AccessDenied, "being deleted, still open elsewhere"),
        CANNOT_DELETE => (AccessDenied, "read-only or in use, cannot be deleted"),

        0xC000_007F => (NoSpace, "disk full"),
        0xC000_0044 | 0xC000_0802 => (NoSpace, "disk quota reached"),
        0xC000_00A2 => (ReadOnly, "the disk is write-protected"),
        0xC000_0033 | 0xC000_003B => (InvalidName, "name refused by the server"),
        0xC000_0106 => (InvalidName, "name too long"),
        0xC000_0101 => (NotEmpty, "the folder is not empty"),

        0xC000_00C9 => (Unreachable, "the share was disconnected by the server"),
        0xC000_0203 | 0xC000_035C => (Unreachable, "the session was closed by the server"),
        0xC000_020C | 0xC000_020D => (Unreachable, "connection lost"),
        0xC000_00B5 => (Unreachable, "the server gave up waiting for its disk"),
        0xC000_00D0 => (Unreachable, "the server refuses more connections"),

        0xC000_00BA => (Unsupported, "is a folder"),
        0xC000_0103 => (Unsupported, "is not a folder"),
        0x8000_002D => (Unsupported, "is a link"),
        0xC000_0257 => (Unsupported, "stored on another server (DFS)"),
        0xC000_0904 => (Unsupported, "file too large for this disk"),
        0xC000_0002 | 0xC000_0003 | 0xC000_0010 | 0xC000_00BB => (Unsupported, "not supported by the server"),
        _ => return Error::new(Io, ::smb::Status::try_display_as_status(status)),
    };
    Error::new(code, format!("{what} (0x{status:08X})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The status has to survive the text that `write_block_zc` and `flush` make of it.
    #[test]
    fn status_of_a_failed_write() {
        for (status, code) in [
            (0xC000_007F, ErrorCode::NoSpace),
            (0xC000_0802, ErrorCode::NoSpace),
            (0xC000_0022, ErrorCode::AccessDenied),
            (0xC000_00C9, ErrorCode::Unreachable),
        ] {
            let lost = std::io::Error::other(SmbError::UnexpectedMessageStatus(status).to_string());
            assert_eq!(from_io(lost).code, code, "{status:#x}");
        }
        let lost = std::io::Error::other(SmbError::ConnectionStopped.to_string());
        assert_eq!(from_io(lost).code, ErrorCode::Unreachable);
    }
}
