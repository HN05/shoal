//! Values written on a link's stream, as the hub sends its members what
//! they follow: each its length in 4 bytes, big-endian, then its
//! MessagePack.
use anyhow::{Result, bail};
use serde::{Serialize, de::DeserializeOwned};
use shoal_protocol::encoding;

use crate::streams::{Incoming, Outgoing};

/// Write `value` on `out` as one message.
pub(crate) async fn write_message(out: &mut Outgoing, value: &impl Serialize) -> Result<()> {
    let encoded = encoding::encode(value)?;
    let length = u32::try_from(encoded.len())?.to_be_bytes();
    out.write(&[length.as_slice(), &encoded].concat()).await
}

/// The messages a stream carries, as they come.
pub(crate) struct Messages {
    incoming: Incoming,
    buffer: Vec<u8>,
}

impl Messages {
    pub(crate) fn new(incoming: Incoming) -> Self {
        Self {
            incoming,
            buffer: Vec::new(),
        }
    }

    /// The next message's value, none once the stream ends.
    pub(crate) async fn next<T: DeserializeOwned>(&mut self) -> Result<Option<T>> {
        loop {
            if let Some(message) = self.take() {
                return Ok(Some(encoding::decode(&message)?));
            }
            match self.incoming.next().await? {
                Some(bytes) => self.buffer.extend(bytes),
                None if self.buffer.is_empty() => return Ok(None),
                None => bail!("the stream ended inside a message"),
            }
        }
    }

    /// The first message the buffer holds whole, taken out of it.
    fn take(&mut self) -> Option<Vec<u8>> {
        let length = u32::from_be_bytes(*self.buffer.first_chunk::<4>()?) as usize;
        let message = self.buffer.get(4..4 + length)?.to_vec();
        self.buffer.drain(..4 + length);
        Some(message)
    }
}

#[cfg(test)]
mod tests;
