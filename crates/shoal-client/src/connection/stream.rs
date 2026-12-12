use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};

use shoal_protocol::{paths::Paths, protocol::Body};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf, ReadHalf, WriteHalf};
#[cfg(not(target_arch = "wasm32"))]
use tokio::net::UnixStream;

/// Where a [`super::Daemon`]'s connections go.
#[derive(Debug, Clone, Copy)]
pub enum Endpoint<'a> {
    /// The socket of the daemon on this machine, whose state directory
    /// `Paths` names.
    #[cfg(not(target_arch = "wasm32"))]
    Socket(&'a Paths),
    /// A gateway, through which a device signed in.
    Gateway(&'a crate::gateway::Device),
}

impl<'a> Endpoint<'a> {
    /// The paths of the daemon on this machine, none through a gateway.
    pub fn local(self) -> Option<&'a Paths> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Socket(paths) => Some(paths),
            Self::Gateway(_) => None,
        }
    }

    /// Hear `body`, the daemon's first reply on a connection.
    pub(crate) async fn heard(self, body: &Body) {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Socket(_) => {}
            // Boxed, so that a request on the socket carries none of it.
            Self::Gateway(device) => Box::pin(device.heard(body)).await,
        }
    }
}

/// One connection to Shoal, carrying the bytes of the local socket's
/// frames both ways, whichever way it reaches the daemon.
#[derive(Debug)]
pub struct Stream(Carrier);

#[derive(Debug)]
enum Carrier {
    #[cfg(not(target_arch = "wasm32"))]
    Socket(UnixStream),
    Relayed(crate::gateway::Relayed),
}

impl Stream {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn socket(stream: UnixStream) -> Self {
        Self(Carrier::Socket(stream))
    }

    /// The socket of the daemon on this machine it connects to, which a
    /// process can hand on as a descriptor, refused through a gateway.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn into_socket(self) -> anyhow::Result<UnixStream> {
        match self.0 {
            Carrier::Socket(stream) => Ok(stream),
            Carrier::Relayed(_) => {
                anyhow::bail!("a connection through a gateway is no socket of this machine")
            }
        }
    }

    /// Its halves, so a task can own the receive half.
    pub fn into_split(self) -> (ReadHalf<Self>, WriteHalf<Self>) {
        tokio::io::split(self)
    }
}

/// The open connection to `endpoint`.
pub(crate) async fn connect(endpoint: Endpoint<'_>) -> anyhow::Result<Stream> {
    match endpoint {
        #[cfg(not(target_arch = "wasm32"))]
        Endpoint::Socket(paths) => super::connect_socket(paths).await.map(Stream::socket),
        // Boxed: a WebSocket's handshake would grow every request's future,
        // which the socket's callers hold deep in their stacks.
        Endpoint::Gateway(device) => {
            let relayed = Box::pin(device.connect()).await?;
            Ok(Stream(Carrier::Relayed(relayed)))
        }
    }
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match &mut self.get_mut().0 {
            #[cfg(not(target_arch = "wasm32"))]
            Carrier::Socket(stream) => Pin::new(stream).poll_read(cx, buf),
            Carrier::Relayed(relayed) => Pin::new(relayed).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match &mut self.get_mut().0 {
            #[cfg(not(target_arch = "wasm32"))]
            Carrier::Socket(stream) => Pin::new(stream).poll_write(cx, buf),
            Carrier::Relayed(relayed) => Pin::new(relayed).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut self.get_mut().0 {
            #[cfg(not(target_arch = "wasm32"))]
            Carrier::Socket(stream) => Pin::new(stream).poll_flush(cx),
            Carrier::Relayed(relayed) => Pin::new(relayed).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut self.get_mut().0 {
            #[cfg(not(target_arch = "wasm32"))]
            Carrier::Socket(stream) => Pin::new(stream).poll_shutdown(cx),
            Carrier::Relayed(relayed) => Pin::new(relayed).poll_shutdown(cx),
        }
    }
}
