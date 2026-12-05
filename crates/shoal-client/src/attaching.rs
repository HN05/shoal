//! Attaching a terminal to an agent's session on whichever machine its
//! space runs. What the session's terminal shows comes back as frames, and
//! the viewer's keys and size go there.
use anyhow::Result;
use futures_util::{SinkExt as _, StreamExt as _};
use shoal_protocol::{
    attaching::{AttachCodec, FromSession, ToSession, Viewer},
    protocol::{Body, SpaceMethod},
    space_names::SpaceSelector,
};
use tokio::{
    io::{BufReader, ReadHalf, WriteHalf},
    net::UnixStream,
};
use tokio_util::codec::{FramedRead, FramedWrite};

use crate::connection::{Daemon, Prepared, Sendable as _, open_buffered};

type Connection = BufReader<UnixStream>;

/// What the attach's terminal shows, as its machine sends it.
pub struct Screen(FramedRead<ReadHalf<Connection>, AttachCodec<FromSession>>);

/// Where the viewer's keys and size go.
pub struct Keys(FramedWrite<WriteHalf<Connection>, AttachCodec<ToSession>>);

/// Attach `viewer` to a session of `space` on the machine that has it.
/// Fails at once when the daemon refuses, as for a space's process, or a
/// space on a machine that is offline.
pub async fn attach(
    daemon: &impl Daemon,
    space: SpaceSelector,
    viewer: Viewer,
) -> Result<(Screen, Keys)> {
    let method = attach_request(space, viewer).into_operation();
    let (connection, body) = open_buffered(daemon, method).await?;
    match body.into_result()? {
        Body::Ok => {}
        body => return Err(body.unexpected("Ok")),
    }
    Ok(split(connection))
}

/// What [`attach`] sends for `viewer` to attach to `space`, as the picker
/// that chooses the space judges it.
pub fn attach_request(space: SpaceSelector, viewer: Viewer) -> Prepared<()> {
    Prepared::new(SpaceMethod::AttachSession { space, viewer })
}

/// The two ways of a connection that carries a terminal's frames. The
/// screen reads `connection`'s buffer first, which holds the bytes that
/// arrived with the answer.
pub(crate) fn split(connection: Connection) -> (Screen, Keys) {
    let (screen, keys) = tokio::io::split(connection);
    let screen = FramedRead::new(screen, AttachCodec::default());
    let keys = FramedWrite::new(keys, AttachCodec::default());
    (Screen(screen), Keys(keys))
}

impl Screen {
    /// The next frame; none once the connection ends without the attach's
    /// exit code, as when the link to its machine drops.
    pub async fn next(&mut self) -> Result<Option<FromSession>> {
        self.0.next().await.transpose()
    }
}

impl Keys {
    pub async fn send(&mut self, frame: ToSession) -> Result<()> {
        self.0.send(frame).await
    }
}

#[cfg(test)]
mod tests;
