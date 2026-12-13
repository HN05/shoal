use anyhow::{Context as _, Result, bail, ensure};
use serde::{Serialize, de::DeserializeOwned};
use shoal_protocol::encoding;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

use crate::compression::{self, Kind};

pub const MESSAGE: usize = 256 << 20;

pub const CHUNK: usize = 64 << 10;

const COMPRESSED: u8 = 0x80;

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

    fn limit(self) -> usize {
        match self {
            Self::Message => MESSAGE,
            Self::Chunk | Self::End => CHUNK,
        }
    }
}

pub struct Message {
    bytes: Vec<u8>,
    compressed: bool,
}

impl Message {
    pub fn of(value: &impl Serialize) -> Result<Self> {
        let encoded = encoding::encode(value).context("write a hub link message")?;
        #[cfg(debug_assertions)]
        compression::samples::keep(value, &encoded);
        Self::within(encoded, MESSAGE)
    }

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

pub struct Chunk {
    bytes: Vec<u8>,
    compressed: bool,
}

impl Chunk {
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

    pub fn open(self) -> Result<Vec<u8>> {
        match self.compressed {
            true => compression::decompress(&self.bytes, CHUNK),
            false => Ok(self.bytes),
        }
    }
}

pub enum Frame {
    Message(Message),
    Chunk(Chunk),
    End(Option<String>),
}

pub struct Writer<W> {
    io: W,
    /// A cancelled write can leave a frame partway, so that no frame can
    /// follow it.
    partway: bool,
}

impl<W: AsyncWrite + Unpin> Writer<W> {
    pub fn new(io: W) -> Self {
        Self { io, partway: false }
    }

    pub fn io(&self) -> &W {
        &self.io
    }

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

    pub async fn close(&mut self) {
        let _ = self.io.shutdown().await;
    }
}

const HEADER: usize = 5;

/// Cancelling a read loses nothing: the
/// next read goes on where it stopped.
pub struct Reader<R> {
    io: R,
    header: [u8; HEADER],
    read: usize,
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

    pub async fn next(&mut self, dropped: impl FnOnce() -> String) -> Result<Frame> {
        match self.frame().await {
            Ok(Some(frame)) => Ok(frame),
            Ok(None) => bail!("{}", dropped()),
            Err(error) => Err(error),
        }
    }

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

    /// Cancelling it loses nothing it keeps.
    pub async fn ended(&mut self) {
        let mut dropped = vec![0; CHUNK];
        while let Ok(1..) = self.io.read(&mut dropped).await {}
    }
}

#[cfg(test)]
mod tests;
