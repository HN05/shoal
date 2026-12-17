use std::{fmt, num::NonZeroU64, time::Duration};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};

use crate::{Error, Result};

const HELLO: u8 = 0x01;
const RESUME: u8 = 0x02;
const WELCOME: u8 = 0x81;
const REJECT: u8 = 0x82;
const WELCOME_BYTES: usize = 32;

/// A single-use ticket from `data.connect` or `session.bootstrap` that opens one block stream.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ticket([u8; 16]);

impl Ticket {
    pub fn parse(text: &str) -> Result<Self> {
        let bytes = URL_SAFE_NO_PAD
            .decode(text)
            .map_err(|error| Error::protocol(format!("invalid data ticket: {error}")))?;
        let bytes = bytes
            .try_into()
            .map_err(|_| Error::protocol("a data ticket is not 16 bytes"))?;
        Ok(Self(bytes))
    }
}

impl fmt::Debug for Ticket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Ticket(<redacted>)")
    }
}

/// The secret that resumes a stream on a new connection. Each WELCOME replaces it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResumeToken([u8; 16]);

impl fmt::Debug for ResumeToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResumeToken(<redacted>)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Welcome {
    pub token: ResumeToken,
    pub retention: Duration,
    pub nonce: NonZeroU64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Welcome(Welcome),
    Reject(RejectReason),
}

/// Why the server refused a data handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectReason {
    /// The ticket or resume token is unknown, expired, used or belongs to someone else.
    UnknownTicket,
    /// This client already streams the same block.
    AlreadyStreaming,
    /// The stream ended, or a resume counted fewer bytes than the server sent.
    Unavailable,
    /// The server is at a connection limit.
    Limit,
    /// The handshake was malformed, or a resume counted more bytes than the server sent.
    Malformed,
    ServerFailed,
    WrongSubprotocol,
    Unknown(u8),
}

impl RejectReason {
    fn from_byte(byte: u8) -> Self {
        match byte {
            0x01 => Self::UnknownTicket,
            0x02 => Self::AlreadyStreaming,
            0x03 => Self::Unavailable,
            0x04 => Self::Limit,
            0x05 => Self::Malformed,
            0x06 => Self::ServerFailed,
            0x07 => Self::WrongSubprotocol,
            other => Self::Unknown(other),
        }
    }

    pub(crate) fn retryable(self) -> bool {
        matches!(self, Self::UnknownTicket | Self::Limit | Self::ServerFailed)
    }
}

impl fmt::Display for RejectReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTicket => {
                f.write_str("the ticket or resume token is unknown, expired or already used")
            }
            Self::AlreadyStreaming => {
                f.write_str("this client already streams the block. Detach the other stream first")
            }
            Self::Unavailable => f.write_str("the stream is no longer available"),
            Self::Limit => f.write_str("the server is at its connection limit"),
            Self::Malformed => f.write_str("the handshake was malformed"),
            Self::ServerFailed => f.write_str("the server failed"),
            Self::WrongSubprotocol => f.write_str("the ticket is for another subprotocol"),
            Self::Unknown(byte) => write!(f, "unknown reason {byte:#04x}"),
        }
    }
}

pub(crate) fn hello(ticket: &Ticket) -> Vec<u8> {
    let mut message = vec![HELLO];
    message.extend(ticket.0);
    message
}

/// A RESUME counts every stream byte delivered so far, across all of the stream's connections.
pub(crate) fn resume(token: &ResumeToken, received: u64) -> Vec<u8> {
    let mut message = vec![RESUME];
    message.extend(token.0);
    message.extend(received.to_le_bytes());
    message
}

pub(crate) fn answer(bytes: &[u8]) -> Result<Answer> {
    match bytes {
        [REJECT, reason, ..] => Ok(Answer::Reject(RejectReason::from_byte(*reason))),
        [WELCOME, ..] if bytes.len() == WELCOME_BYTES => {
            let token = ResumeToken(bytes[1..17].try_into().expect("16 bytes"));
            let retention_ms = u32::from_le_bytes(bytes[20..24].try_into().expect("4 bytes"));
            let nonce = u64::from_le_bytes(bytes[24..32].try_into().expect("8 bytes"));
            let nonce = NonZeroU64::new(nonce)
                .ok_or_else(|| Error::protocol("the data WELCOME has a zero channel nonce"))?;
            Ok(Answer::Welcome(Welcome {
                token,
                retention: Duration::from_millis(retention_ms.into()),
                nonce,
            }))
        }
        _ => Err(Error::protocol(format!(
            "invalid data handshake answer of {} bytes",
            bytes.len()
        ))),
    }
}
