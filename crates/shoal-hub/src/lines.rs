//! JSON values written one per line on a link's stream, as the hub sends
//! its members what they follow.
use anyhow::{Result, anyhow};
use serde::{Serialize, de::DeserializeOwned};

use crate::streams::{Incoming, Outgoing};

/// Write `value` on `out` as one line.
pub(crate) async fn write_line(out: &mut Outgoing, value: &impl Serialize) -> Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    out.write(&line).await
}

/// The JSON lines a stream carries, as they come.
pub(crate) struct Lines {
    incoming: Incoming,
    buffer: Vec<u8>,
}

impl Lines {
    pub(crate) fn new(incoming: Incoming) -> Self {
        Self {
            incoming,
            buffer: Vec::new(),
        }
    }

    /// The next line's value, none once the stream ends.
    pub(crate) async fn next<T: DeserializeOwned>(&mut self) -> Result<Option<T>> {
        loop {
            if let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=end).collect();
                return Ok(Some(serde_json::from_slice(&line)?));
            }
            match self.incoming.next().await? {
                Some(bytes) => self.buffer.extend(bytes),
                None if self.buffer.is_empty() => return Ok(None),
                None => return Err(anyhow!("the stream ended inside a line")),
            }
        }
    }
}
