//! A link's frames as WebSocket messages: JSON frames as text, the others
//! as binary.
use anyhow::Result;
use futures_util::{Sink, SinkExt as _, StreamExt as _};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::mpsc,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Error, Message},
};

use super::{Channel, Payload, Wire};

impl Channel {
    /// A channel over `socket`, a frame per message.
    pub fn websocket<S>(socket: WebSocketStream<S>) -> Self
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (sink, stream) = socket.split();
        Self::new(|incoming| read_messages(stream, incoming), Messages(sink))
    }
}

/// Pass each frame of `stream` to `incoming`, until it closes or fails.
async fn read_messages(
    mut stream: impl futures_util::Stream<Item = Result<Message, Error>> + Unpin,
    incoming: mpsc::Sender<Result<Payload>>,
) {
    loop {
        let payload = match stream.next().await {
            None | Some(Ok(Message::Close(_))) => return,
            Some(Ok(Message::Text(text))) => Ok(Payload::Text(text.as_str().to_owned())),
            Some(Ok(Message::Binary(bytes))) => Ok(Payload::Binary(bytes.into())),
            Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => continue,
            Some(Err(error)) => Err(error.into()),
        };
        let failed = payload.is_err();
        if incoming.send(payload).await.is_err() || failed {
            return;
        }
    }
}

/// A WebSocket that takes a frame per message.
struct Messages<S>(S);

impl<S> Wire for Messages<S>
where
    S: Sink<Message, Error = Error> + Send + Unpin + 'static,
{
    async fn write(&mut self, payload: Payload) -> Result<()> {
        let message = match payload {
            Payload::Text(text) => Message::text(text),
            Payload::Binary(bytes) => Message::binary(bytes),
        };
        Ok(self.0.send(message).await?)
    }

    async fn close(&mut self) {
        let _ = self.0.close().await;
    }
}
