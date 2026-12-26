use anyhow::{Result, bail};
use serde::{Serialize, de::DeserializeOwned};
use shoal_protocol::encoding;

use crate::{
    streams::{Incoming, Outgoing},
    time::UnixTime,
};

pub(crate) async fn write_message(out: &mut Outgoing, value: &impl Serialize) -> Result<()> {
    let encoded = encoding::encode(value)?;
    let length = u32::try_from(encoded.len())?.to_be_bytes();
    out.write(&[length.as_slice(), &encoded].concat()).await
}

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

    pub(crate) fn heard(&self) -> UnixTime {
        self.incoming.heard()
    }

    fn take(&mut self) -> Option<Vec<u8>> {
        let length = u32::from_be_bytes(*self.buffer.first_chunk::<4>()?) as usize;
        let message = self.buffer.get(4..4 + length)?.to_vec();
        self.buffer.drain(..4 + length);
        Some(message)
    }
}

#[cfg(test)]
mod tests;
