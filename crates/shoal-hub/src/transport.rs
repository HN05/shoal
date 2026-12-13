//! Each direction runs in a task of its own, so waiting for a frame never
//! holds up sending one. The frames a side of another release must read,
//! the opening, a refusal before the link is sealed and a member's proof in
//! answer to it, go as JSON text.
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use serde::{Serialize, de::DeserializeOwned};
use shoal_protocol::hub::link::{Frame, SILENCE};
use tokio::{
    sync::{mpsc, oneshot},
    task::{AbortHandle, JoinHandle},
};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::sealing::{Keys, Opener, Sealer};

const MAX_FRAME: usize = 1 << 20;

const MAX_CARRIED: usize = records::RECORD + ring::aead::MAX_TAG_LEN;

/// Few, so
/// that what the link multiplexes waits in its streams, where it can
/// interleave, rather than here.
const QUEUED: usize = 4;

const CLOSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

pub fn websocket_limits() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_CARRIED))
        .max_frame_size(Some(MAX_CARRIED))
}

enum Payload {
    Text(String),
    Binary(Vec<u8>),
}

struct Encoded {
    binary: Vec<u8>,
    json: Option<String>,
}

impl Encoded {
    fn binary(frame: &Frame) -> Result<Self> {
        Ok(Self {
            binary: binary::encode(frame, true)?,
            json: None,
        })
    }

    fn readable(frame: &impl Serialize) -> Result<Self> {
        Ok(Self {
            binary: binary::encode(frame, true)?,
            json: Some(serde_json::to_string(frame)?),
        })
    }

    fn payload(self, sealer: Option<&mut Sealer>) -> Payload {
        match (sealer, self.json) {
            (Some(sealer), _) => Payload::Binary(sealer.seal(self.binary)),
            (None, Some(json)) => Payload::Text(json),
            (None, None) => Payload::Binary(self.binary),
        }
    }
}

pub struct Channel {
    incoming: mpsc::Receiver<Result<Payload>>,
    outgoing: mpsc::Sender<Out>,
    opener: Option<Opener>,
    /// Only the other
    /// side of the key exchange can send.
    sealed_last: bool,
    _reader: Reader,
    writer: Writer,
}

struct Writer(JoinHandle<()>);

impl Drop for Writer {
    fn drop(&mut self) {
        self.0.abort();
    }
}

enum Out {
    Frame {
        frame: Encoded,
        written: Option<oneshot::Sender<()>>,
    },
    Seal(Box<Sealer>),
    Record(Vec<u8>),
}

struct Reader(AbortHandle);

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Channel {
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

    pub async fn send(&self, frame: &Frame) -> Result<()> {
        self.queue(Encoded::binary(frame)?, None).await
    }

    pub async fn send_written(&self, frame: &Frame) -> Result<()> {
        self.queue_written(Encoded::binary(frame)?).await
    }

    /// A side of another release reads JSON text.
    pub async fn send_json(&self, frame: &impl Serialize) -> Result<()> {
        self.queue(Encoded::readable(frame)?, None).await
    }

    pub async fn send_json_written(&self, frame: &impl Serialize) -> Result<()> {
        self.queue_written(Encoded::readable(frame)?).await
    }

    async fn queue_written(&self, frame: Encoded) -> Result<()> {
        let written = async {
            let (written, wrote) = oneshot::channel();
            self.queue(frame, Some(written)).await?;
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
        (self.outgoing.send(out).await).map_err(|_| anyhow!("the link closed"))
    }

    pub async fn seal(&mut self, keys: Keys) -> Result<()> {
        let Keys { sending, receiving } = keys;
        self.opener = Some(receiving);
        (self.outgoing.send(Out::Seal(Box::new(sending))).await)
            .map_err(|_| anyhow!("the link closed"))
    }

    pub async fn close_with(self, frame: &impl Serialize) {
        let _ = self.send_json(frame).await;
        self.close().await;
    }

    pub async fn close(self) {
        let Self {
            outgoing,
            mut writer,
            ..
        } = self;
        drop(outgoing);
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, &mut writer.0).await;
    }

    pub async fn receive<T: DeserializeOwned>(&mut self) -> Result<Option<T>> {
        let Some(payload) = self.incoming.recv().await else {
            return Ok(None);
        };
        self.read(payload?).map(Some)
    }

    pub fn sealed_last(&self) -> bool {
        self.sealed_last
    }

    /// A refusal before the first sealed frame comes as JSON text: the hub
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

trait Wire: Send + 'static {
    fn write(&mut self, payload: Payload) -> impl Future<Output = Result<()>> + Send;
    fn close(&mut self) -> impl Future<Output = ()> + Send;
}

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
