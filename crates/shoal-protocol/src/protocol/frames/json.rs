//! Frames as lines of JSON, which a member's hub link opens with, since
//! every release reads that opening.
use anyhow::{Context as _, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

use super::{MAX_FRAME, decode, incomplete};

/// How a connection encodes its frames, which the first byte of its
/// opening shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// Length-prefixed MessagePack.
    MessagePack,
    /// A line of JSON a frame, which a connection that opens with `{` speaks
    /// for its lifetime.
    Json,
}

impl Encoding {
    /// The encoding of a frame whose first byte is `first`: no length up to
    /// [`MAX_FRAME`] starts with `{`.
    pub fn of_first(first: u8) -> Self {
        if first == b'{' {
            Self::Json
        } else {
            Self::MessagePack
        }
    }

    pub async fn write<T: Serialize>(
        self,
        stream: &mut (impl AsyncWrite + Unpin),
        value: &T,
    ) -> Result<()> {
        let bytes = match self {
            Self::MessagePack => super::frame(value)?,
            Self::Json => line(value)?,
        };
        stream.write_all(&bytes).await?;
        stream.flush().await?;
        Ok(())
    }

    /// The value a frame's payload in this encoding holds.
    pub fn decode<T: DeserializeOwned>(self, payload: &[u8]) -> Result<T> {
        match self {
            Self::MessagePack => decode(payload),
            Self::Json => serde_json::from_slice(payload).context("invalid protocol message"),
        }
    }
}

/// The line of JSON of `value`.
fn line(value: &impl Serialize) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    if bytes.len() > MAX_FRAME {
        return Err(super::FrameTooLarge { bytes: bytes.len() }.into());
    }
    Ok(bytes)
}

/// The line that `start`, already read, begins and `stream` continues. It
/// reads a byte at a time, so the stream holds what follows the line.
pub(super) async fn rest_of_line(
    stream: &mut (impl AsyncRead + Unpin),
    start: &[u8],
) -> Result<Vec<u8>> {
    let mut line = start.to_vec();
    while !line.ends_with(b"\n") {
        ensure!(
            line.len() < MAX_FRAME,
            "protocol frame exceeds {MAX_FRAME} bytes"
        );
        let mut byte = [0];
        stream.read_exact(&mut byte).await.map_err(incomplete)?;
        line.push(byte[0]);
    }
    Ok(line)
}
