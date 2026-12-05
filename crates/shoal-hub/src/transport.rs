//! A link's transport: its frames as WebSocket messages, or as frames of a
//! byte stream. Each direction runs in a task of its own, so waiting for a
//! frame never holds up sending one.
//!
//! A frame is MessagePack, compressed as [`binary`] says, sealed once the
//! channel is, and goes as binary. The frames a side of another release
//! must read, the opening and a refusal before the link is sealed, go as
//! JSON text instead. On a byte stream, a binary frame is its length in 4
//! bytes, big-endian, then its bytes, and a text frame is a line. Once the
//! handshake is done, the channel carries [`Records`].
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use serde::{Serialize, de::DeserializeOwned};
use shoal_protocol::hub::link::{Frame, SILENCE};
use tokio::{
    sync::{mpsc, oneshot},
    task::{AbortHandle, JoinHandle},
};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::sealing::{Keys, Opener, Sealer};

/// The largest frame either side takes.
const MAX_FRAME: usize = 16 << 20;

/// The largest frame the transport carries: a sealed record.
const MAX_CARRIED: usize = records::RECORD + ring::aead::MAX_TAG_LEN;

/// Frames waiting to be sent before a sender waits.
const QUEUED: usize = 64;

/// How long closing a channel waits for its queued frames to go.
const CLOSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// The limits a link's WebSocket holds a message, and each of its
/// fragments, to: [`MAX_CARRIED`].
pub fn websocket_limits() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_CARRIED))
        .max_frame_size(Some(MAX_CARRIED))
}

/// A frame as the transport carries it.
enum Payload {
    /// JSON, which a side of any release reads.
    Text(String),
    /// MessagePack, sealed once the channel is.
    Binary(Vec<u8>),
}

/// A frame as a sender queues it: its binary frame, and its JSON when it
/// goes as text until the channel is sealed.
struct Encoded {
    binary: Vec<u8>,
    json: Option<String>,
}

impl Encoded {
    /// `frame`, compressed unless it carries a stream's chunk, which
    /// compressed itself so that the hub relays it as it came.
    fn binary(frame: &Frame) -> Result<Self> {
        let compress = !matches!(frame, Frame::Data { .. });
        Ok(Self {
            binary: binary::encode(frame, compress)?,
            json: None,
        })
    }

    fn readable(frame: &impl Serialize) -> Result<Self> {
        Ok(Self {
            binary: binary::encode(frame, true)?,
            json: Some(serde_json::to_string(frame)?),
        })
    }

    /// What the transport carries of this frame, sealed with `sealer` once
    /// the channel is sealed.
    fn payload(self, sealer: Option<&mut Sealer>) -> Payload {
        match (sealer, self.json) {
            (Some(sealer), _) => Payload::Binary(sealer.seal(self.binary)),
            (None, Some(json)) => Payload::Text(json),
            (None, None) => Payload::Binary(self.binary),
        }
    }
}

/// One side of an open transport.
pub struct Channel {
    incoming: mpsc::Receiver<Result<Payload>>,
    outgoing: mpsc::Sender<Out>,
    /// Opens the frames received once the channel is sealed.
    opener: Option<Opener>,
    /// Whether the last frame received came sealed, which only the other
    /// side of the key exchange can send.
    sealed_last: bool,
    _reader: Reader,
    writer: Writer,
}

/// The task that writes a channel's frames, which ends with it.
struct Writer(JoinHandle<()>);

impl Drop for Writer {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// What the writer takes, in the order senders queued it.
enum Out {
    /// A frame, with whom to tell once it is written.
    Frame {
        frame: Encoded,
        written: Option<oneshot::Sender<()>>,
    },
    /// Seal every later frame with this.
    Seal(Box<Sealer>),
    /// A record of the byte stream that follows the handshake, which goes
    /// sealed.
    Record(Vec<u8>),
}

/// The task that reads a channel's frames, which ends with it.
struct Reader(AbortHandle);

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// What sends frames on a [`Channel`], which tasks other than its reader
/// hold.
#[derive(Clone)]
pub struct Sender(mpsc::Sender<Out>);

impl Sender {
    pub async fn send(&self, frame: &Frame) -> Result<()> {
        self.queue(Encoded::binary(frame)?, None).await
    }

    /// Send `frame` as JSON text, which a side of another release reads,
    /// unless the channel is sealed by the time it goes.
    pub async fn send_json(&self, frame: &impl Serialize) -> Result<()> {
        self.queue(Encoded::readable(frame)?, None).await
    }

    /// Queue `frame` unless the queue is full, as it stays once the other
    /// side stopped reading, so a loop that sends it never waits.
    pub fn try_send(&self, frame: &Frame) -> Result<()> {
        let out = Out::Frame {
            frame: Encoded::binary(frame)?,
            written: None,
        };
        self.0.try_send(out).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => anyhow!("the other side stopped reading"),
            mpsc::error::TrySendError::Closed(_) => anyhow!("the link closed"),
        })
    }

    /// Send `frame` and return once it is written to the transport. Fails once
    /// the other side has read nothing for [`SILENCE`], whether the frame waited
    /// to be queued or to be written.
    pub async fn send_written(&self, frame: &Frame) -> Result<()> {
        let written = async {
            let (written, wrote) = oneshot::channel();
            self.queue(Encoded::binary(frame)?, Some(written)).await?;
            wrote
                .await
                .map_err(|_| anyhow!("the link closed before the frame went"))
        };
        match tokio::time::timeout(SILENCE, written).await {
            Ok(written) => written,
            Err(_) => bail!("the other side read nothing for {}s", SILENCE.as_secs()),
        }
    }

    async fn queue(&self, frame: Encoded, written: Option<oneshot::Sender<()>>) -> Result<()> {
        let out = Out::Frame { frame, written };
        (self.0.send(out).await).map_err(|_| anyhow!("the link closed"))
    }
}

impl Channel {
    /// A channel whose frames `read` passes on as it receives them, and
    /// `wire` writes.
    fn new<F>(read: impl FnOnce(mpsc::Sender<Result<Payload>>) -> F, wire: impl Wire) -> Self
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let (incoming, received) = mpsc::channel(QUEUED);
        let (outgoing, to_send) = mpsc::channel(QUEUED);
        Self {
            incoming: received,
            outgoing,
            opener: None,
            sealed_last: false,
            _reader: Reader(tokio::spawn(read(incoming)).abort_handle()),
            writer: Writer(tokio::spawn(write_frames(wire, to_send))),
        }
    }

    pub fn sender(&self) -> Sender {
        Sender(self.outgoing.clone())
    }

    pub async fn send(&self, frame: &Frame) -> Result<()> {
        self.sender().send(frame).await
    }

    pub async fn send_json(&self, frame: &impl Serialize) -> Result<()> {
        self.sender().send_json(frame).await
    }

    /// Seal the frames sent after those already queued, and open those
    /// received from the next one on.
    pub async fn seal(&mut self, keys: Keys) -> Result<()> {
        let Keys { sending, receiving } = keys;
        self.opener = Some(receiving);
        (self.outgoing.send(Out::Seal(Box::new(sending))).await)
            .map_err(|_| anyhow!("the link closed"))
    }

    /// Send `frame` as [`Sender::send_json`] does, then close the channel
    /// once it went, or the other side stopped reading.
    pub async fn close_with(self, frame: &impl Serialize) {
        let _ = self.send_json(frame).await;
        let Self {
            outgoing,
            mut writer,
            ..
        } = self;
        drop(outgoing);
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, &mut writer.0).await;
    }

    /// The next frame, none once the other side closed the link.
    pub async fn receive<T: DeserializeOwned>(&mut self) -> Result<Option<T>> {
        let Some(payload) = self.incoming.recv().await else {
            return Ok(None);
        };
        self.read(payload?).map(Some)
    }

    /// Whether the last frame received came sealed, so that the other side
    /// of the key exchange sent it.
    pub fn sealed_last(&self) -> bool {
        self.sealed_last
    }

    /// The frame `payload` carries, opened once the channel is sealed. A
    /// refusal before the first sealed frame comes as JSON text: the hub
    /// refuses some links before it can seal them. Anyone between the sides
    /// could send one, so [`Self::sealed_last`] tells it apart.
    fn read<T: DeserializeOwned>(&mut self, payload: Payload) -> Result<T> {
        self.sealed_last = false;
        match (payload, &mut self.opener) {
            (Payload::Text(text), opener) => {
                let taken =
                    (opener.as_ref()).is_none_or(|opener| opener.fresh() && is_refusal(&text));
                ensure!(
                    taken,
                    "an unsealed frame on a sealed hub link: {}",
                    excerpt(&text)
                );
                serde_json::from_str(&text)
                    .with_context(|| format!("unreadable hub link frame: {}", excerpt(&text)))
            }
            (Payload::Binary(bytes), None) => binary::decode(&bytes),
            (Payload::Binary(bytes), Some(opener)) => {
                let frame = binary::decode(&opener.open(bytes)?)?;
                self.sealed_last = true;
                Ok(frame)
            }
        }
    }

    /// The next frame, which must come.
    pub async fn expect<T: DeserializeOwned>(&mut self) -> Result<T> {
        match self.receive().await? {
            Some(frame) => Ok(frame),
            None => bail!("the link closed"),
        }
    }
}

fn is_refusal(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text)
        .is_ok_and(|frame| frame.get("refused").is_some())
}

/// Where a writer puts a frame.
trait Wire: Send + 'static {
    /// Write `payload` whole, failing once the transport is gone.
    fn write(&mut self, payload: Payload) -> impl Future<Output = Result<()>> + Send;
    fn close(&mut self) -> impl Future<Output = ()> + Send;
}

/// Write each frame and record `to_send` passes to `wire`, until the
/// channel closes or a write fails. Seals frames once it receives a sealer,
/// and tells each waiting sender once its frame is written.
async fn write_frames(mut wire: impl Wire, mut to_send: mpsc::Receiver<Out>) {
    let mut sealer = None;
    while let Some(out) = to_send.recv().await {
        let (payload, written) = match out {
            Out::Seal(next) => {
                sealer = Some(*next);
                continue;
            }
            Out::Frame { frame, written } => (frame.payload(sealer.as_mut()), written),
            // A record goes only sealed.
            Out::Record(record) => match sealer.as_mut() {
                Some(sealer) => (Payload::Binary(sealer.seal(record)), None),
                None => return,
            },
        };
        if wire.write(payload).await.is_err() {
            return;
        }
        if let Some(written) = written {
            let _ = written.send(());
        }
    }
    wire.close().await;
}

/// The start of `text`, enough to tell what it is.
fn excerpt(text: &str) -> &str {
    let end = (text.char_indices().map(|(at, _)| at))
        .nth(200)
        .unwrap_or(text.len());
    &text[..end]
}

mod binary;
mod records;
mod stream;
mod websocket;

pub use records::Records;

#[cfg(test)]
pub(crate) mod tests;
