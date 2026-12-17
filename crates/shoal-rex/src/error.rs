use std::{fmt, io, path::PathBuf};

use tokio_tungstenite::tungstenite;

use crate::{API_REVISION, data::RejectReason};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug)]
pub enum Error {
    Connect {
        socket: PathBuf,
        source: io::Error,
    },
    Transport(tungstenite::Error),
    Revision {
        server: u64,
    },
    Protocol(String),
    RequestTooLarge {
        method: String,
        bytes: usize,
        limit: usize,
    },
    Api {
        method: String,
        code: String,
        status: u16,
        message: String,
    },
    ControlLost,
    ControlClosed,
    DataRejected(RejectReason),
    Closed {
        code: u16,
        reason: String,
    },
    DataLost,
    StreamLost(Box<Error>),
    StreamEnded,
}

impl Error {
    /// Whether the same operation can succeed if the caller tries it again later.
    pub fn retryable(&self) -> bool {
        match self {
            Self::Connect { .. }
            | Self::Transport(_)
            | Self::ControlLost
            | Self::DataLost
            | Self::StreamLost(_) => true,
            Self::Api { code, status, .. } => {
                matches!(
                    code.as_str(),
                    "conflict" | "timeout" | "client_unavailable" | "internal"
                ) || *status >= 500
            }
            Self::DataRejected(reason) => reason.retryable(),
            Self::Revision { .. }
            | Self::Protocol(_)
            | Self::RequestTooLarge { .. }
            | Self::ControlClosed
            | Self::Closed { .. }
            | Self::StreamEnded => false,
        }
    }

    pub(crate) fn protocol(what: impl fmt::Display) -> Self {
        Self::Protocol(what.to_string())
    }

    /// Whether the server says the session or block that a request named is gone.
    pub(crate) fn is_missing_target(&self) -> bool {
        matches!(self, Self::Api { code, .. } if code == "not_found" || code == "session_not_found")
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect { socket, source } => write!(
                f,
                "could not connect to the Rex server at {}: {source}. Start the server and retry",
                socket.display()
            ),
            Self::Transport(error) => write!(f, "the Rex connection failed: {error}"),
            Self::Revision { server } => write!(
                f,
                "the Rex server speaks API revision {server}, but Shoal requires revision \
                 {API_REVISION}. Restart the dedicated Rex server with the pinned release"
            ),
            Self::Protocol(what) => write!(f, "the Rex server broke the protocol: {what}"),
            Self::RequestTooLarge {
                method,
                bytes,
                limit,
            } => write!(
                f,
                "the {method} request is {bytes} bytes, above the Rex server's limit of {limit} \
                 bytes. Send less data per request"
            ),
            Self::Api {
                method,
                code,
                status,
                message,
            } => write!(
                f,
                "Rex refused {method} ({code}, status {status}): {message}"
            ),
            Self::ControlLost => write!(
                f,
                "the Rex control connection dropped and is reconnecting. Check the state, then \
                 retry the request"
            ),
            Self::ControlClosed => write!(f, "the Rex control connection has closed"),
            Self::DataRejected(reason) => {
                write!(f, "Rex refused the block stream: {reason}")
            }
            Self::Closed { code, reason } => write!(
                f,
                "Rex closed the connection with status {code}: {}",
                if reason.is_empty() {
                    "no reason"
                } else {
                    reason
                }
            ),
            Self::DataLost => write!(f, "the block stream's connection dropped"),
            Self::StreamLost(last) => write!(
                f,
                "the block stream could not recover before the server stopped keeping it: \
                 {last}. Open the stream again"
            ),
            Self::StreamEnded => write!(f, "the block stream has ended"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Connect { source, .. } => Some(source),
            Self::Transport(error) => Some(error),
            Self::StreamLost(last) => Some(last.as_ref()),
            _ => None,
        }
    }
}

impl From<tungstenite::Error> for Error {
    fn from(error: tungstenite::Error) -> Self {
        Self::Transport(error)
    }
}
