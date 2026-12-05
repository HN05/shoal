//! The frames inside one stream of a link: a call or reply as a message,
//! a stream's bytes as chunks, and the end of what one side writes. Each
//! frame is its length in 4 bytes, big-endian, a byte that says what it is
//! and whether it is compressed, then its bytes. `docs/design/hub.md`
//! (Compression) says what is compressed and how.
use anyhow::{Context as _, Result, bail, ensure};
use serde::{Serialize, de::DeserializeOwned};
use shoal_protocol::encoding;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

use crate::compression::{self, Kind};

/// The most a message holds, compressed or not.
pub const MESSAGE: usize = 256 << 20;

/// The most of a stream's bytes a chunk holds, compressed or not.
pub const CHUNK: usize = 64 << 10;

/// The bit of a frame's kind byte that says its bytes are compressed.
const COMPRESSED: u8 = 0x80;

/// What a frame is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    Message,
    Chunk,
    End,
}

impl Is {
    fn byte(self) -> u8 {
        match self {
            Self::Message => 0,
            Self::Chunk => 1,
            Self::End => 2,
        }
    }

    fn read(byte: u8) -> Result<Self> {
        match byte & !COMPRESSED {
            0 => Ok(Self::Message),
            1 => Ok(Self::Chunk),
            2 => Ok(Self::End),
            other => bail!("a hub link frame of unknown kind {other}"),
        }
    }

    /// The most bytes a frame of this kind holds.
    fn limit(self) -> usize {
        match self {
            Self::Message => MESSAGE,
            Self::Chunk | Self::End => CHUNK,
        }
    }
}

/// A message as it crosses the link: its MessagePack, compressed when that
/// makes it smaller.
pub struct Message {
    bytes: Vec<u8>,
    compressed: bool,
}

impl Message {
    /// `value` as a message, refused when it holds more than [`MESSAGE`].
    pub fn of(value: &impl Serialize) -> Result<Self> {
        let encoded = encoding::encode(value).context("write a hub link message")?;
        #[cfg(debug_assertions)]
        compression::samples::keep(value, &encoded);
        Self::within(encoded, MESSAGE)
    }

    /// The message of the MessagePack `encoded`, refused when it holds more
    /// than `limit` bytes, which a reader refuses once decompressed.
    fn within(encoded: Vec<u8>, limit: usize) -> Result<Self> {
        ensure!(
            encoded.len() <= limit,
            "a hub link message of {} bytes, past the {limit} it may hold",
            encoded.len()
        );
        Ok(match compression::compress(&encoded, Kind::Message) {
            Some(bytes) => Self {
                bytes,
                compressed: true,
            },
            None => Self {
                bytes: encoded,
                compressed: false,
            },
        })
    }

    /// The value the message holds.
    fn value<T: DeserializeOwned>(&self) -> Result<T> {
        let decompressed;
        let encoded = match self.compressed {
            true => {
                decompressed = compression::decompress(&self.bytes, MESSAGE)?;
                &decompressed
            }
            false => &self.bytes,
        };
        encoding::decode(encoded).context("read a hub link message")
    }
}

/// Some of a stream's bytes, as they cross the link: compressed, or as they
/// are.
pub struct Chunk {
    bytes: Vec<u8>,
    compressed: bool,
}

impl Chunk {
    /// The chunk of `bytes`, at most [`CHUNK`] of them, compressed when that
    /// makes it smaller.
    pub fn of(bytes: &[u8]) -> Self {
        match compression::compress(bytes, Kind::Chunk) {
            Some(compressed) => Self {
                bytes: compressed,
                compressed: true,
            },
            None => Self {
                bytes: bytes.to_vec(),
                compressed: false,
            },
        }
    }

    /// The stream's bytes it carries.
    pub fn open(self) -> Result<Vec<u8>> {
        match self.compressed {
            true => compression::decompress(&self.bytes, CHUNK),
            false => Ok(self.bytes),
        }
    }
}

/// A frame as a reader takes it.
pub enum Frame {
    Message(Message),
    Chunk(Chunk),
    /// The end of what the other side writes, with why it failed, if it
    /// did.
    End(Option<String>),
}

/// Writes frames on one stream.
pub struct Writer<W> {
    io: W,
    /// Whether a frame went only partway, as when a write was cancelled,
    /// so that no frame can follow it.
    partway: bool,
}

impl<W: AsyncWrite + Unpin> Writer<W> {
    pub fn new(io: W) -> Self {
        Self { io, partway: false }
    }

    /// What it writes to.
    pub fn io(&self) -> &W {
        &self.io
    }

    /// Whether a frame went only partway, which leaves the stream unable
    /// to carry another.
    pub fn partway(&self) -> bool {
        self.partway
    }

    pub async fn message(&mut self, message: &Message) -> Result<()> {
        self.frame(Is::Message, message.compressed, &message.bytes)
            .await
    }

    pub async fn chunk(&mut self, chunk: &Chunk) -> Result<()> {
        self.frame(Is::Chunk, chunk.compressed, &chunk.bytes).await
    }

    /// The end of what this side writes, with `error` when it failed, cut
    /// to what a frame holds.
    pub async fn end(&mut self, error: Option<&str>) -> Result<()> {
        let error = error.map(|error| shoal_text::cut_bytes(error.to_owned(), CHUNK));
        let bytes = error.unwrap_or_default();
        self.frame(Is::End, false, bytes.as_bytes()).await
    }

    async fn frame(&mut self, is: Is, compressed: bool, bytes: &[u8]) -> Result<()> {
        let mut kind = is.byte();
        if compressed {
            kind |= COMPRESSED;
        }
        let length = u32::try_from(bytes.len())?.to_be_bytes();
        let header = [length.as_slice(), &[kind]].concat();
        ensure!(
            !self.partway,
            "the stream's last frame went only partway, so no frame can follow it"
        );
        self.partway = true;
        self.io.write_all(&header).await?;
        self.io.write_all(bytes).await?;
        self.io.flush().await?;
        self.partway = false;
        Ok(())
    }

    /// Close this side of the stream for writing, once what it wrote went.
    pub async fn close(&mut self) {
        let _ = self.io.shutdown().await;
    }
}

/// The length and kind byte that start a frame.
const HEADER: usize = 5;

/// Reads frames from one stream. Cancelling a read loses nothing: the
/// next read goes on where it stopped.
pub struct Reader<R> {
    io: R,
    header: [u8; HEADER],
    /// How much of the header came.
    read: usize,
    /// The bytes of the frame whose header came, as far as they came.
    body: Vec<u8>,
}

impl<R: AsyncRead + Unpin> Reader<R> {
    pub fn new(io: R) -> Self {
        Self {
            io,
            header: [0; HEADER],
            read: 0,
            body: Vec::new(),
        }
    }

    /// The next frame. A stream that ends before its end frame fails with
    /// `dropped`, which says why.
    pub async fn next(&mut self, dropped: impl FnOnce() -> String) -> Result<Frame> {
        match self.frame().await {
            Ok(Some(frame)) => Ok(frame),
            Ok(None) => bail!("{}", dropped()),
            Err(error) => Err(error),
        }
    }

    /// The next frame, which must be a message, as the value it holds.
    pub async fn message<T: DeserializeOwned>(
        &mut self,
        dropped: impl FnOnce() -> String,
    ) -> Result<T> {
        match self.next(dropped).await? {
            Frame::Message(message) => message.value(),
            Frame::Chunk(_) => bail!("a stream's bytes where a hub link message belongs"),
            Frame::End(Some(error)) => bail!("{error}"),
            Frame::End(None) => bail!("a stream's end where a hub link message belongs"),
        }
    }

    /// The next frame, none once the stream ended, as after its other side
    /// dropped it.
    async fn frame(&mut self) -> Result<Option<Frame>> {
        while self.read < HEADER {
            let read = self.io.read(&mut self.header[self.read..]).await?;
            if read == 0 {
                return Ok(None);
            }
            self.read += read;
        }
        let [a, b, c, d, kind] = self.header;
        let length = u32::from_be_bytes([a, b, c, d]) as usize;
        let is = Is::read(kind)?;
        ensure!(
            length <= is.limit(),
            "a hub link frame of {length} bytes, past the {} it may hold",
            is.limit()
        );
        while self.body.len() < length {
            let mut bytes = vec![0; (length - self.body.len()).min(CHUNK)];
            let read = self.io.read(&mut bytes).await?;
            if read == 0 {
                return Ok(None);
            }
            self.body.extend_from_slice(&bytes[..read]);
        }
        self.read = 0;
        let bytes = std::mem::take(&mut self.body);
        let compressed = kind & COMPRESSED != 0;
        Ok(Some(match is {
            Is::Message => Frame::Message(Message { bytes, compressed }),
            Is::Chunk => Frame::Chunk(Chunk { bytes, compressed }),
            Is::End if bytes.is_empty() => Frame::End(None),
            Is::End => Frame::End(Some(String::from_utf8_lossy(&bytes).into_owned())),
        }))
    }

    /// Resolves once the stream ends, as once its other side dropped it,
    /// dropping whatever still comes: once a reader that wants nothing more
    /// hears of its other side's going. Cancelling it loses nothing it
    /// keeps.
    pub async fn ended(&mut self) {
        let mut dropped = vec![0; CHUNK];
        while let Ok(1..) = self.io.read(&mut dropped).await {}
    }
}

#[cfg(test)]
mod tests;
