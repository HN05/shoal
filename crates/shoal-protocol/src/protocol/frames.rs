//! Reading and writing the socket's frames, and splitting what does not fit
//! in one. A frame is its length in 4 bytes, big-endian, then its
//! MessagePack.
use super::Response;
use crate::encoding;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub use json::Encoding;

mod json;

/// The most bytes of a frame, its length included.
pub const MAX_FRAME: usize = 64 * 1024;

/// The bytes that hold a frame's length.
const LENGTH: usize = 4;

/// The frame of `value`: its length, then its MessagePack.
pub fn frame(value: &(impl Serialize + ?Sized)) -> Result<Vec<u8>> {
    let encoded = encoding::encode(value)?;
    let bytes = LENGTH + encoded.len();
    if bytes > MAX_FRAME {
        return Err(FrameTooLarge { bytes }.into());
    }
    let length = u32::try_from(encoded.len())?.to_be_bytes();
    Ok([length.as_slice(), &encoded].concat())
}

/// The value whose MessagePack a frame's `payload` holds.
pub fn decode<T: DeserializeOwned>(payload: &[u8]) -> Result<T> {
    encoding::decode(payload).context("invalid protocol message")
}

pub async fn write<T: Serialize>(stream: &mut (impl AsyncWrite + Unpin), value: &T) -> Result<()> {
    stream.write_all(&frame(value)?).await?;
    stream.flush().await?;
    Ok(())
}

/// The next frame's value. A reply in JSON is a daemon of an earlier
/// release's, which fails as its [`ProtocolMismatch`](crate::connection::ProtocolMismatch).
pub async fn read<T: DeserializeOwned>(stream: &mut (impl AsyncRead + Unpin)) -> Result<T> {
    match read_frame(stream).await? {
        (Encoding::MessagePack, payload) => decode(&payload),
        (Encoding::Json, line) => Err(json::earlier_daemon(&line)),
    }
}

/// The first frame of a connection, the client's request, with the
/// encoding the client chose for the connection.
pub async fn read_opening(stream: &mut (impl AsyncRead + Unpin)) -> Result<(Encoding, Vec<u8>)> {
    read_frame(stream).await
}

/// The next frame's payload, in the encoding its first byte shows. It
/// reads no byte past the frame, so the stream holds what follows it.
async fn read_frame(stream: &mut (impl AsyncRead + Unpin)) -> Result<(Encoding, Vec<u8>)> {
    let mut length = [0; LENGTH];
    stream.read_exact(&mut length).await.map_err(incomplete)?;
    if Encoding::of_first(length[0]) == Encoding::Json {
        return Ok((Encoding::Json, json::rest_of_line(stream, &length).await?));
    }
    let mut payload = vec![0; payload_length(length)?];
    stream.read_exact(&mut payload).await.map_err(incomplete)?;
    Ok((Encoding::MessagePack, payload))
}

/// The payload length that a frame's `length` bytes state, within
/// [`MAX_FRAME`].
fn payload_length(length: [u8; LENGTH]) -> Result<usize> {
    let payload = u32::from_be_bytes(length) as usize;
    ensure!(
        LENGTH + payload <= MAX_FRAME,
        "protocol frame exceeds {MAX_FRAME} bytes"
    );
    Ok(payload)
}

/// A read that the peer cut off, possibly partway through a frame, as the
/// end of the stream.
fn incomplete(error: std::io::Error) -> anyhow::Error {
    if error.kind() != std::io::ErrorKind::UnexpectedEof {
        return error.into();
    }
    std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        "incomplete protocol frame",
    )
    .into()
}

/// A response, joining the pages of one sent in several frames.
pub async fn read_response(stream: &mut (impl AsyncRead + Unpin)) -> Result<Response> {
    let mut response: Response = read(stream).await?;
    while response.more {
        let page: Response = read(stream).await?;
        response.join(page)?;
    }
    response.body = response.body.joined()?;
    Ok(response)
}

/// Bytes of a stream as they arrive, from which each frame is taken once it
/// is whole.
#[derive(Debug, Default)]
pub struct FrameBuffer(Vec<u8>);

impl FrameBuffer {
    pub fn extend(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    /// The payload of the first frame the buffer holds whole, taken out of
    /// it; none while that frame is incomplete. A reply in JSON fails as
    /// [`read`] says.
    pub fn take(&mut self) -> Result<Option<Vec<u8>>> {
        let Some(&length) = self.0.first_chunk::<LENGTH>() else {
            return Ok(None);
        };
        if Encoding::of_first(length[0]) == Encoding::Json {
            return json::take_line(&self.0).map_or(Ok(None), Err);
        }
        let end = LENGTH + payload_length(length)?;
        if self.0.len() < end {
            return Ok(None);
        }
        let payload = self.0[LENGTH..end].to_vec();
        self.0.drain(..end);
        Ok(Some(payload))
    }

    /// The value of the first whole frame, taken out of the buffer.
    pub fn take_value<T: DeserializeOwned>(&mut self) -> Result<Option<T>> {
        self.take()?.map(|payload| decode(&payload)).transpose()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whatever the buffer holds past its whole frames.
    pub fn into_rest(self) -> Vec<u8> {
        self.0
    }
}

/// Responses read one after another from a stream, such as a subscription's,
/// in a way that loses nothing when a read is cancelled: the start of a frame
/// and the earlier pages of a response wait for the next read.
pub struct Responses<R> {
    reader: R,
    /// Bytes read past the last whole frame.
    buffer: FrameBuffer,
    /// A paged response whose remaining pages have yet to arrive.
    joined: Option<Response>,
}

impl<R: AsyncRead + Unpin> Responses<R> {
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            buffer: FrameBuffer::default(),
            joined: None,
        }
    }

    /// The next response, joining the pages of one sent in several frames.
    pub async fn next(&mut self) -> Result<Response> {
        loop {
            let page: Response = self.frame().await?;
            let Some(mut response) = self.joined.take() else {
                if page.more {
                    self.joined = Some(page);
                    continue;
                }
                return Ok(page);
            };
            response.join(page)?;
            if !response.more {
                response.body = response.body.joined()?;
                return Ok(response);
            }
            self.joined = Some(response);
        }
    }

    /// The next frame. A read fills the buffer only once it returns, so a
    /// cancelled one leaves it as it was.
    async fn frame<T: DeserializeOwned>(&mut self) -> Result<T> {
        loop {
            if let Some(value) = self.buffer.take_value()? {
                return Ok(value);
            }
            let mut chunk = [0u8; 8192];
            let read = self.reader.read(&mut chunk).await?;
            if read == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "incomplete protocol frame",
                )
                .into());
            }
            self.buffer.extend(&chunk[..read]);
        }
    }
}

/// `items` in pages that each fit in a frame with room for the envelope,
/// in order. There is always a first page, empty when `items` is.
pub fn frame_pages<T: Serialize>(items: Vec<T>) -> Result<Vec<Vec<T>>> {
    const PAGE_BYTES: usize = MAX_FRAME - 1024;
    let mut pages = vec![Vec::new()];
    let mut bytes = 0;
    for item in items {
        let size = encoding::encode(&item)?.len();
        let page = pages.last_mut().expect("pages start with one");
        if bytes + size > PAGE_BYTES && !page.is_empty() {
            pages.push(Vec::new());
            bytes = 0;
        }
        bytes += size;
        pages.last_mut().expect("pages start with one").push(item);
    }
    Ok(pages)
}

/// `bytes` in pieces that each fit in a frame's page, even where a relay
/// carries each byte as a number of its own.
pub fn byte_pieces(bytes: &[u8]) -> Vec<Vec<u8>> {
    bytes.chunks(PIECE_BYTES).map(<[u8]>::to_vec).collect()
}

/// `text` in pieces that each fit in a frame's page, each a run of whole
/// characters.
pub fn text_pieces(text: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut end = rest.len().min(PIECE_BYTES);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let (piece, tail) = rest.split_at(end);
        pieces.push(piece.to_owned());
        rest = tail;
    }
    pieces
}

/// The most bytes of a piece.
const PIECE_BYTES: usize = MAX_FRAME / 4;

/// A message longer than [`MAX_FRAME`]; none of it was written.
#[derive(Debug)]
pub struct FrameTooLarge {
    pub bytes: usize,
}

impl std::fmt::Display for FrameTooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the {}-byte message exceeds the {MAX_FRAME}-byte protocol frame",
            self.bytes
        )
    }
}

impl std::error::Error for FrameTooLarge {}

#[cfg(test)]
mod tests;
