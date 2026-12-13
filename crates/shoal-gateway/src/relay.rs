//! Each WebSocket carries one connection as described in `docs/design/gateway.md` under Relay.
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use backon::ExponentialBuilder;
use futures_util::{Sink, SinkExt as _, Stream, StreamExt as _};
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use shoal_protocol::{
    devices::{AccessToken, ConnectionKey},
    protocol::{ErrorCode, FrameBuffer, MAX_FRAME, RemoteError, Request},
};
use shoal_retry::Delays;
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _},
    sync::watch,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{self, Message, protocol::WebSocketConfig},
};

use crate::Gateway;

pub(crate) type Socket = WebSocketStream<TokioIo<Upgraded>>;

/// How long an app has to send its access token and its request once its
/// WebSocket opens.
const OPENING_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the gateway waits for an app to read the WebSocket's close.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// The most bytes the gateway reads from the daemon before it passes them
/// on as one message.
const MOST_READ: usize = MAX_FRAME;

/// The limits of a relayed WebSocket.
pub(crate) fn limits() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME))
}

/// The delays before asking again to renew a connection the daemon does
/// not know yet.
fn renewal_retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_millis(50))
        .with_max_delay(Duration::from_secs(5))
}

/// What the daemon made of a renewal of a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Renewal {
    Renewed,
    /// It knows no such connection of the device: it has not opened it yet,
    /// as the request that opens it may still be on its way, or the token is
    /// another device's.
    Unknown,
}

/// What an app's WebSocket opens with: its access token, then its request,
/// and whatever bytes followed the request.
struct Opening {
    access: AccessToken,
    request: Request,
    rest: Vec<u8>,
}

impl Gateway {
    /// Relay the connection `socket` carries until either side ends it, or
    /// the daemon ends it once the device's token expires unrenewed or the
    /// device is revoked.
    pub(crate) async fn relay(&self, mut socket: Socket) {
        let opened = tokio::time::timeout(OPENING_TIMEOUT, opening(&mut socket)).await;
        let relayed = match opened {
            Ok(Ok(opening)) => self.carry(&mut socket, opening).await,
            Ok(Err(error)) => Err(error),
            Err(_) => Err(anyhow::anyhow!(
                "the app sent no access token and request within {}s",
                OPENING_TIMEOUT.as_secs()
            )),
        };
        if let Err(error) = relayed {
            crate::log(&format!("relay: {error:#}"));
        }
        close(&mut socket).await;
    }

    /// Pass `opening`'s request to the daemon, then the rest of the
    /// connection both ways, renewing it with each access token the app
    /// sends.
    async fn carry(&self, socket: &mut Socket, opening: Opening) -> Result<()> {
        let connection = ConnectionKey::generate();
        let request = (self.daemon).relayed(opening.request, opening.access, connection.clone());
        let stream = shoal_client::devices::open_relayed(&self.daemon, &request).await?;
        let (reader, writer) = stream.into_split();
        let renew = |token| self.renew(&connection, token);
        pass_on(socket, reader, writer, opening.rest, renew).await
    }

    /// Keep `connection` open until the app's renewed access token
    /// `token` expires.
    async fn renew(&self, connection: &ConnectionKey, token: String) -> Result<Renewal> {
        let access = AccessToken::from(token);
        let renewed =
            shoal_client::devices::renew_connection(&self.daemon, connection.clone(), access).await;
        match renewed {
            Ok(()) => Ok(Renewal::Renewed),
            Err(error) if refused_as_unknown(&error) => Ok(Renewal::Unknown),
            Err(error) => Err(error.context("renew the connection")),
        }
    }
}

/// Whether the daemon refused a renewal for a connection it does not know.
fn refused_as_unknown(error: &anyhow::Error) -> bool {
    (error.downcast_ref::<RemoteError>()).is_some_and(|remote| remote.code == ErrorCode::NotFound)
}

/// Close `socket`, or give up once the app reads nothing for
/// [`CLOSE_TIMEOUT`]: an app that never reads would hold its connection.
async fn close<S>(socket: &mut S)
where
    S: Sink<Message, Error = tungstenite::Error> + Unpin,
{
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, socket.close()).await;
}

/// The access token, a text message, then the request, one frame of the
/// local socket's over as many binary messages as the app splits it into.
async fn opening<S>(socket: &mut S) -> Result<Opening>
where
    S: Stream<Item = Result<Message, tungstenite::Error>> + Unpin,
{
    let access = match next(socket).await? {
        Message::Text(token) => AccessToken::from(token.as_str().to_owned()),
        _ => bail!("the app's first message is not its access token"),
    };
    let mut sent = FrameBuffer::default();
    loop {
        if let Some(request) = sent.take_value::<Request>()? {
            let rest = sent.into_rest();
            return Ok(Opening {
                access,
                request,
                rest,
            });
        }
        match next(socket).await? {
            Message::Binary(bytes) if bytes.is_empty() => {
                bail!("the app ended its upload before completing its request")
            }
            Message::Binary(bytes) => sent.extend(&bytes),
            _ => bail!("the app sent its request as text"),
        }
    }
}

/// Pass the daemon's bytes from `reader` to the app, and `sent`, the app's
/// bytes that came with its request, then its binary messages to `writer`,
/// as they come, until either side closes. Each text message is an access
/// token, which `renew` renews the connection with. Each direction, and the
/// renewals, go on while the others wait, so a side that writes before it
/// reads blocks neither.
async fn pass_on<S, Renewed>(
    socket: &mut S,
    reader: impl AsyncRead + Unpin,
    writer: impl AsyncWrite + Unpin,
    sent: Vec<u8>,
    renew: impl FnMut(String) -> Renewed,
) -> Result<()>
where
    S: Stream<Item = Result<Message, tungstenite::Error>>
        + Sink<Message, Error = tungstenite::Error>
        + Unpin,
    Renewed: Future<Output = Result<Renewal>>,
{
    let (mut to_app, mut from_app) = socket.split();
    let (tokens, latest) = watch::channel(None);
    tokio::select! {
        answered = to_the_app(reader, &mut to_app) => answered,
        uploaded = to_the_daemon(sent, &mut from_app, writer, &tokens) => uploaded,
        refused = renewing(latest, renew) => refused,
    }
}

/// Pass the daemon's bytes from `reader` to the app until the daemon
/// closes the connection.
async fn to_the_app(
    mut reader: impl AsyncRead + Unpin,
    to_app: &mut (impl Sink<Message, Error = tungstenite::Error> + Unpin),
) -> Result<()> {
    let mut chunk = vec![0u8; MOST_READ];
    loop {
        let read = reader.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        to_app.send(Message::binary(chunk[..read].to_vec())).await?;
    }
}

async fn to_the_daemon(
    sent: Vec<u8>,
    from_app: &mut (impl Stream<Item = Result<Message, tungstenite::Error>> + Unpin),
    mut writer: impl AsyncWrite + Unpin,
    tokens: &watch::Sender<Option<String>>,
) -> Result<()> {
    writer.write_all(&sent).await?;
    let mut upload = Some(writer);
    while let Some(message) = from_app.next().await.transpose()? {
        match message {
            Message::Binary(bytes) => forward_upload(&mut upload, &bytes).await?,
            Message::Text(token) => {
                tokens.send_replace(Some(token.as_str().to_owned()));
            }
            Message::Close(_) => return Ok(()),
            Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
        }
    }
    Ok(())
}

async fn forward_upload(upload: &mut Option<impl AsyncWrite + Unpin>, bytes: &[u8]) -> Result<()> {
    let writer = upload
        .as_mut()
        .context("the app sent a binary message after ending its upload")?;
    if bytes.is_empty() {
        writer.shutdown().await?;
        *upload = None;
    } else {
        writer.write_all(bytes).await?;
    }
    Ok(())
}

/// Renew the connection with each token `latest` gives, asking again,
/// after growing delays, while the daemon does not know the connection yet,
/// until a newer token replaces it. Ends only with a refusal of another
/// kind, which ends the relay.
async fn renewing<Renewed>(
    mut latest: watch::Receiver<Option<String>>,
    mut renew: impl FnMut(String) -> Renewed,
) -> Result<()>
where
    Renewed: Future<Output = Result<Renewal>>,
{
    let mut delays = Delays::new(renewal_retries());
    let mut pending = None;
    loop {
        let Some(token) = pending.take() else {
            if latest.changed().await.is_err() {
                return std::future::pending().await;
            }
            pending = latest.borrow_and_update().clone();
            delays.reset();
            continue;
        };
        if renew(token.clone()).await? == Renewal::Renewed {
            continue;
        }
        tokio::select! {
            () = tokio::time::sleep(delays.take()) => pending = Some(token),
            _ = latest.changed() => {
                pending = latest.borrow_and_update().clone();
                delays.reset();
            }
        }
    }
}

/// The next message that carries data.
async fn next<S>(socket: &mut S) -> Result<Message>
where
    S: Stream<Item = Result<Message, tungstenite::Error>> + Unpin,
{
    loop {
        let message = socket
            .next()
            .await
            .context("the app closed the WebSocket")??;
        match message {
            Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
            Message::Close(_) => bail!("the app closed the WebSocket"),
            message => return Ok(message),
        }
    }
}

#[cfg(test)]
mod tests;
