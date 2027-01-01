use anyhow::Result;
use shoal_protocol::protocol::{self, Body, Response};
use tokio::{io::AsyncWrite, sync::OwnedRwLockReadGuard};

use crate::gates::Gates;

pub type OperationGuard = OwnedRwLockReadGuard<()>;

/// Base64 in a frame, with room for the rest of the frame.
pub const CHUNK: usize = (protocol::MAX_FRAME - (8 << 10)) / 4 * 3;

pub async fn write_frames(
    stream: &mut (impl AsyncWrite + Unpin),
    response: Response,
) -> Result<()> {
    for frame in response.frames()? {
        protocol::write(stream, &frame).await?;
    }
    Ok(())
}

pub struct Frames<'a> {
    gates: &'a Gates,
    writer: tokio::net::unix::OwnedWriteHalf,
    id: u64,
}

impl<'a> Frames<'a> {
    pub fn new(gates: &'a Gates, writer: tokio::net::unix::OwnedWriteHalf, id: u64) -> Self {
        Self { gates, writer, id }
    }

    pub async fn send(&mut self, body: Body) -> Result<bool> {
        let Some(_operation) = self.gates.try_operation() else {
            return Ok(false);
        };
        protocol::write(&mut self.writer, &Response::new(self.id, body)).await?;
        Ok(true)
    }
}

/// A client sends nothing after its request, so anything readable means it
/// closed the connection.
pub async fn hangup(stream: &mut (impl tokio::io::AsyncRead + Unpin)) {
    let mut closed = [0u8; 1];
    let _ = tokio::io::AsyncReadExt::read(stream, &mut closed).await;
}
