//! The relay: each WebSocket carries one connection to Shoal for a device,
//! its binary messages the frames the local socket carries.
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use futures_util::{SinkExt as _, StreamExt as _};
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use shoal_protocol::{
    devices::{AccessToken, ConnectionKey},
    protocol::{self, FrameBuffer, MAX_FRAME, Request},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::unix::{OwnedReadHalf, OwnedWriteHalf},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, protocol::WebSocketConfig},
};

use crate::Gateway;

pub(crate) type Socket = WebSocketStream<TokioIo<Upgraded>>;

/// How long an app has to send its access token and its request once its
/// WebSocket opens.
const OPENING_TIMEOUT: Duration = Duration::from_secs(30);

/// The length of a frame's length.
const LENGTH: usize = 4;

/// The limits of a relayed WebSocket: a message carries one frame.
pub(crate) fn limits() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME))
}

/// What an app's WebSocket opens with: its access token, then its request.
struct Opening {
    access: AccessToken,
    request: Request,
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
        let _ = socket.close(None).await;
    }

    /// Pass `opening`'s request to the daemon, then the rest of the
    /// connection both ways.
    async fn carry(&self, socket: &mut Socket, opening: Opening) -> Result<()> {
        let connection = ConnectionKey::generate();
        let request = (self.daemon).relayed(opening.request, opening.access, connection.clone());
        let stream = shoal_client::devices::open_relayed(&self.daemon, &request).await?;
        let (reader, writer) = stream.into_split();
        self.pass_on(socket, reader, writer, &connection).await
    }

    /// Pass the daemon's frames to the app and the app's to the daemon,
    /// renewing `connection` with each access token the app sends, until
    /// either side closes.
    async fn pass_on(
        &self,
        socket: &mut Socket,
        mut reader: OwnedReadHalf,
        mut writer: OwnedWriteHalf,
        connection: &ConnectionKey,
    ) -> Result<()> {
        let mut answered = FrameBuffer::default();
        let mut chunk = vec![0u8; MAX_FRAME];
        loop {
            tokio::select! {
                read = reader.read(&mut chunk) => {
                    let read = read?;
                    if read == 0 {
                        return Ok(());
                    }
                    answered.extend(&chunk[..read]);
                    for frame in whole_frames(&mut answered)? {
                        socket.send(Message::binary(frame)).await?;
                    }
                }
                message = socket.next() => {
                    let Some(message) = message.transpose()? else {
                        return Ok(());
                    };
                    match message {
                        Message::Binary(frame) => writer.write_all(&frame).await?,
                        Message::Text(token) => self.renew(connection, token.as_str()).await?,
                        Message::Close(_) => return Ok(()),
                        Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
                    }
                }
            }
        }
    }

    /// Keep `connection` open until the app's renewed access token
    /// `token` expires.
    async fn renew(&self, connection: &ConnectionKey, token: &str) -> Result<()> {
        let access = AccessToken::from(token.to_owned());
        shoal_client::devices::renew_connection(&self.daemon, connection.clone(), access)
            .await
            .context("renew the connection")
    }
}

/// The access token, a text message, then the request, a binary one.
async fn opening(socket: &mut Socket) -> Result<Opening> {
    let access = match next(socket).await? {
        Message::Text(token) => AccessToken::from(token.as_str().to_owned()),
        _ => bail!("the app's first message is not its access token"),
    };
    let request = match next(socket).await? {
        Message::Binary(frame) => request_of(&frame)?,
        _ => bail!("the app's second message is not its request"),
    };
    Ok(Opening { access, request })
}

/// The next message that carries data.
async fn next(socket: &mut Socket) -> Result<Message> {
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

/// The request in `frame`, one frame of the local socket's.
fn request_of(frame: &[u8]) -> Result<Request> {
    let (length, payload) = frame
        .split_first_chunk::<LENGTH>()
        .context("the request's frame has no length")?;
    ensure!(
        u32::from_be_bytes(*length) as usize == payload.len(),
        "the request's frame is not one whole frame"
    );
    protocol::decode(payload)
}

/// Each whole frame `buffer` holds, with its length, leaving the start of
/// the next one.
fn whole_frames(buffer: &mut FrameBuffer) -> Result<Vec<Vec<u8>>> {
    let mut frames = Vec::new();
    while let Some(payload) = buffer.take()? {
        let length = u32::try_from(payload.len())?.to_be_bytes();
        frames.push([length.as_slice(), &payload].concat());
    }
    Ok(frames)
}

#[cfg(test)]
mod tests;
