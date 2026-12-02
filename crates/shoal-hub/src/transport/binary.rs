//! A binary frame's bytes, before sealing: a byte that says how its
//! message goes, then the message's MessagePack, compressed or as it is.
use anyhow::{Context as _, Result, bail};
use serde::{Serialize, de::DeserializeOwned};
use shoal_protocol::encoding;

use super::MAX_FRAME;
use crate::compression::{self, Kind};

/// How a binary frame holds its message, which its first byte says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    Plain,
    Compressed,
}

impl Body {
    fn byte(self) -> u8 {
        match self {
            Self::Plain => 0,
            Self::Compressed => 1,
        }
    }

    fn read(byte: u8) -> Result<Self> {
        match byte {
            0 => Ok(Self::Plain),
            1 => Ok(Self::Compressed),
            other => bail!("a hub link frame whose body is of unknown kind {other}"),
        }
    }
}

/// The frame of `message`, compressed when `compress` and that makes it
/// smaller.
pub(super) fn encode(message: &impl Serialize, compress: bool) -> Result<Vec<u8>> {
    let encoded = encoding::encode(message).context("write a hub link frame")?;
    let compressed = compress
        .then(|| {
            #[cfg(debug_assertions)]
            compression::samples::keep(message, &encoded);
            compression::compress(&encoded, Kind::Message)
        })
        .flatten();
    let (body, bytes) = match &compressed {
        Some(compressed) => (Body::Compressed, compressed),
        None => (Body::Plain, &encoded),
    };
    let mut frame = Vec::with_capacity(1 + bytes.len());
    frame.push(body.byte());
    frame.extend_from_slice(bytes);
    Ok(frame)
}

/// The message the frame `bytes` holds.
pub(super) fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let unreadable = || format!("unreadable hub link frame of {} bytes", bytes.len());
    let (&first, body) = bytes.split_first().with_context(unreadable)?;
    let decompressed;
    let message = match Body::read(first)? {
        Body::Plain => body,
        Body::Compressed => {
            decompressed = compression::decompress(body, MAX_FRAME).with_context(unreadable)?;
            &decompressed
        }
    };
    encoding::decode(message).with_context(unreadable)
}

#[cfg(test)]
mod tests;
