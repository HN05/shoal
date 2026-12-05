//! A link's frames on a byte stream, such as a command's standard input and
//! output: a JSON frame as a line, any other as its length, then its bytes.
use anyhow::{Result, ensure};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt as _, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _},
    sync::mpsc,
};

use super::{Channel, MAX_CARRIED, Payload, Wire};

impl Channel {
    /// A channel over the byte streams `reader` and `writer`.
    pub fn stream(
        reader: impl AsyncBufRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
    ) -> Self {
        Self::new(|incoming| read_frames(reader, incoming), Framed(writer))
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
) {
    loop {
        let frame = read_frame(&mut reader).await;
        let ended = !matches!(frame, Ok(Some(_)));
        let Some(frame) = frame.transpose() else {
            return;
        };
        if incoming.send(frame).await.is_err() || ended {
            return;
        }
    }
}

/// The next frame of `reader`, none at its end. A first byte of `{` starts
/// a line: no length up to [`MAX_CARRIED`] starts with it.
async fn read_frame(reader: &mut (impl AsyncBufRead + Send + Unpin)) -> Result<Option<Payload>> {
    let Some(&first) = reader.fill_buf().await?.first() else {
        return Ok(None);
    };
    if first == b'{' {
        return Ok(Some(Payload::Text(read_line(reader).await?)));
    }
    let mut length = [0; 4];
    read_whole(reader, &mut length).await?;
    let length = u32::from_be_bytes(length) as usize;
    ensure!(
        length <= MAX_CARRIED,
        "a hub link frame exceeds {MAX_CARRIED} bytes"
    );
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

/// The line that starts at `reader`.
async fn read_line(reader: &mut (impl AsyncBufRead + Send + Unpin)) -> Result<String> {
    let mut bytes = Vec::new();
    (reader.take(MAX_CARRIED as u64 + 1))
        .read_until(b'\n', &mut bytes)
        .await?;
    ensure!(
        bytes.len() <= MAX_CARRIED,
        "a hub link frame exceeds {MAX_CARRIED} bytes"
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
