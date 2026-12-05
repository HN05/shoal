//! A link's frames on a byte stream, such as a command's standard input and
//! output: a JSON frame as a line, any other as its length, then its bytes.
use anyhow::{Result, ensure};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt as _, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _},
    sync::mpsc,
};

use super::{Channel, MAX_CARRIED, MAX_FRAME, Payload, Wire};

impl Channel {
    /// A channel over the byte streams `reader` and `writer`.
    pub fn stream(
        reader: impl AsyncBufRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
    ) -> Self {
        Self::framing(reader, writer, MAX_CARRIED)
    }

    /// A channel whose frames go in the records that follow this sealed
    /// channel's handshake.
    pub fn framed(self) -> anyhow::Result<Self> {
        let (reader, writer) = tokio::io::split(self.into_records()?);
        Ok(Self::framing(
            tokio::io::BufReader::new(reader),
            writer,
            MAX_FRAME,
        ))
    }

    /// A channel over `reader` and `writer`, whose frames hold at most
    /// `limit` bytes.
    fn framing(
        reader: impl AsyncBufRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
        limit: usize,
    ) -> Self {
        Self::new(
            move |incoming| read_frames(reader, incoming, limit),
            Framed(writer),
        )
    }
}

/// A byte stream that takes frames.
struct Framed<W>(W);

impl<W: AsyncWrite + Send + Unpin + 'static> Wire for Framed<W> {
    async fn write(&mut self, payload: Payload) -> Result<()> {
        let bytes = match payload {
            Payload::Text(text) => [text.as_bytes(), b"\n"].concat(),
            Payload::Binary(bytes) => {
                let length = u32::try_from(bytes.len())?.to_be_bytes();
                [length.as_slice(), &bytes].concat()
            }
        };
        self.0.write_all(&bytes).await?;
        Ok(self.0.flush().await?)
    }

    async fn close(&mut self) {
        let _ = self.0.shutdown().await;
    }
}

/// Pass each frame of `reader` to `incoming`, until it ends or fails.
async fn read_frames(
    mut reader: impl AsyncBufRead + Send + Unpin,
    incoming: mpsc::Sender<Result<Payload>>,
    limit: usize,
) {
    loop {
        let frame = read_frame(&mut reader, limit).await;
        let ended = !matches!(frame, Ok(Some(_)));
        let Some(frame) = frame.transpose() else {
            return;
        };
        if incoming.send(frame).await.is_err() || ended {
            return;
        }
    }
}

/// The next frame of `reader`, of at most `limit` bytes, none at its end. A
/// first byte of `{` starts a line: no length up to [`MAX_FRAME`] starts
/// with it.
async fn read_frame(
    reader: &mut (impl AsyncBufRead + Send + Unpin),
    limit: usize,
) -> Result<Option<Payload>> {
    let Some(&first) = reader.fill_buf().await?.first() else {
        return Ok(None);
    };
    if first == b'{' {
        return Ok(Some(Payload::Text(read_line(reader, limit).await?)));
    }
    let mut length = [0; 4];
    read_whole(reader, &mut length).await?;
    let length = u32::from_be_bytes(length) as usize;
    ensure!(length <= limit, "a hub link frame exceeds {limit} bytes");
    let mut bytes = vec![0; length];
    read_whole(reader, &mut bytes).await?;
    Ok(Some(Payload::Binary(bytes)))
}

/// Fill `bytes` from `reader`, which must hold them.
async fn read_whole(
    reader: &mut (impl AsyncBufRead + Send + Unpin),
    bytes: &mut [u8],
) -> Result<()> {
    match reader.read_exact(bytes).await {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            anyhow::bail!("the link closed partway through a frame")
        }
        Err(error) => Err(error.into()),
    }
}

/// The line that starts at `reader`, of at most `limit` bytes.
async fn read_line(
    reader: &mut (impl AsyncBufRead + Send + Unpin),
    limit: usize,
) -> Result<String> {
    let mut bytes = Vec::new();
    (reader.take(limit as u64 + 1))
        .read_until(b'\n', &mut bytes)
        .await?;
    ensure!(
        bytes.len() <= limit,
        "a hub link frame exceeds {limit} bytes"
    );
    ensure!(
        bytes.last() == Some(&b'\n'),
        "the link closed partway through a frame"
    );
    bytes.pop();
    Ok(String::from_utf8(bytes)?)
}

#[cfg(test)]
mod tests;
