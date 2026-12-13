use std::{
    future::pending,
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use anyhow::Result;
use futures_util::{Sink, SinkExt as _, Stream, StreamExt as _};
use shoal_protocol::{
    devices::AccessToken,
    gateway::{WebUrl, paths},
    protocol::MAX_FRAME,
    time::UnixTime,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, DuplexStream, ReadBuf},
    sync::{Mutex, oneshot},
};

use super::session::Session;

/// What the app sends the gateway on a relayed connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sent {
    /// An access token, as text: the first one opens the connection, and
    /// each later one renews it.
    Token(AccessToken),
    /// Bytes the local socket would carry, in a binary message.
    Bytes(Vec<u8>),
}

/// A WebSocket to the gateway's relay: what the app sends, and the bytes
/// of the binary messages it receives until the gateway closes it.
pub(crate) trait Socket:
    Sink<Sent, Error = anyhow::Error> + Stream<Item = Result<Vec<u8>>> + Unpin
{
}

impl<S> Socket for S where
    S: Sink<Sent, Error = anyhow::Error> + Stream<Item = Result<Vec<u8>>> + Unpin
{
}

/// One connection to Shoal through the gateway's relay, as
/// `docs/design/gateway.md` describes under Relay. A task carries its bytes
/// both ways and renews it with each of the device's access tokens, until
/// either side ends it.
#[derive(Debug)]
pub(crate) struct Relayed {
    app: DuplexStream,
    /// Ends the task once the app drops the connection.
    _dropped: oneshot::Sender<()>,
}

/// How long a relay's WebSocket has to open, so that a peer that takes the
/// connection and never answers fails it as an unreachable gateway.
const OPEN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Where the gateway at `gateway` relays connections, as a WebSocket URL.
pub(crate) fn relay_url(gateway: &WebUrl) -> String {
    let url = gateway.join(paths::RELAY);
    match url.strip_prefix("https://") {
        Some(rest) => format!("wss://{rest}"),
        None => url.replacen("http://", "ws://", 1),
    }
}

/// A connection through the gateway of `session`'s device.
pub(crate) async fn open(session: Arc<Session>) -> Result<Relayed> {
    let (gateway, access, expires_at) = session.access().await.map_err(unreachable)?;
    let url = relay_url(&gateway);
    let opened = crate::clock::timeout(OPEN_TIMEOUT, session.web().socket(&url)).await;
    let socket = opened.unwrap_or_else(|_| {
        let limit = OPEN_TIMEOUT.as_secs();
        Err(anyhow::anyhow!(
            "the gateway's relay at {url} did not open within {limit}s"
        ))
    });
    let mut socket = socket.map_err(unreachable)?;
    socket
        .send(Sent::Token(access))
        .await
        .map_err(unreachable)?;
    let (app, ours) = tokio::io::duplex(MAX_FRAME);
    let (dropped, gone) = oneshot::channel();
    let next = move |expires_at| session.clone().after(expires_at);
    crate::platform::spawn(carry(socket, ours, gone, next, expires_at));
    Ok(Relayed {
        app,
        _dropped: dropped,
    })
}

/// `error`, which kept the connection from opening, as the socket's
/// callers tell a daemon they cannot reach, so that they try again as they
/// do on the socket. A device that signed out is no such failure.
fn unreachable(error: anyhow::Error) -> anyhow::Error {
    if error.is::<super::SignedOut>() {
        return error;
    }
    let refused = io::Error::new(io::ErrorKind::ConnectionRefused, format!("{error:#}"));
    anyhow::Error::new(refused).context("could not reach Shoal through the gateway")
}

/// Carry the app's bytes from `ours` to `socket` and the gateway's back,
/// and send each access token `next` gives after the one expiring at
/// `expires_at`, until the gateway closes the WebSocket or the app drops
/// the connection. The app's end of its bytes leaves the gateway's
/// flowing: a WebSocket has no half-close.
pub(crate) async fn carry<S, Next>(
    socket: S,
    ours: DuplexStream,
    gone: oneshot::Receiver<()>,
    next: impl Fn(UnixTime) -> Next,
    expires_at: UnixTime,
) where
    S: Socket,
    Next: Future<Output = Option<(AccessToken, UnixTime)>>,
{
    let (to_gateway, mut from_gateway) = socket.split();
    let to_gateway = Mutex::new(to_gateway);
    let (mut from_app, mut to_app) = tokio::io::split(ours);
    let upload = async {
        let _ = upload(&mut from_app, &to_gateway).await;
        pending::<()>().await
    };
    let download = download(&mut from_gateway, &mut to_app);
    let renewals = renewals(&to_gateway, next, expires_at);
    tokio::select! {
        () = upload => {}
        _ = download => {}
        () = renewals => {}
        _ = gone => {}
    }
    let _ = to_gateway.lock().await.close().await;
}

/// Send the app's bytes to the gateway until the app ends them.
async fn upload(
    from_app: &mut (impl AsyncRead + Unpin),
    to_gateway: &Mutex<impl Sink<Sent, Error = anyhow::Error> + Unpin>,
) -> Result<()> {
    let mut chunk = vec![0u8; MAX_FRAME];
    loop {
        let read = from_app.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        let bytes = Sent::Bytes(chunk[..read].to_vec());
        to_gateway.lock().await.send(bytes).await?;
    }
}

/// Pass the gateway's bytes to the app until the gateway closes the
/// WebSocket.
async fn download(
    from_gateway: &mut (impl Stream<Item = Result<Vec<u8>>> + Unpin),
    to_app: &mut (impl AsyncWrite + Unpin),
) -> Result<()> {
    while let Some(bytes) = from_gateway.next().await {
        to_app.write_all(&bytes?).await?;
    }
    Ok(())
}

/// Send each access token `next` gives, the first after the one expiring
/// at `expires_at`; stop once the device signed out, leaving the daemon to
/// close the connection.
async fn renewals<Next>(
    to_gateway: &Mutex<impl Sink<Sent, Error = anyhow::Error> + Unpin>,
    next: impl Fn(UnixTime) -> Next,
    mut expires_at: UnixTime,
) where
    Next: Future<Output = Option<(AccessToken, UnixTime)>>,
{
    loop {
        let Some((access, renewed_until)) = next(expires_at).await else {
            return pending().await;
        };
        if to_gateway
            .lock()
            .await
            .send(Sent::Token(access))
            .await
            .is_err()
        {
            return pending().await;
        }
        expires_at = renewed_until;
    }
}

impl AsyncRead for Relayed {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().app).poll_read(cx, buf)
    }
}

impl AsyncWrite for Relayed {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().app).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().app).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().app).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests;
