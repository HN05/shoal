//! The send half of a wrapper's connection, which the relay and the space's
//! status reports share: each control goes out whole, never between the
//! bytes of another.
use anyhow::Result;
use tokio::{net::unix::OwnedWriteHalf, sync::Mutex};

use crate::protocol::{Control, Encoding};

pub struct Controls {
    writer: Mutex<OwnedWriteHalf>,
    /// The encoding the wrapper's connection chose.
    encoding: Encoding,
}

impl Controls {
    pub fn new(writer: OwnedWriteHalf, encoding: Encoding) -> Self {
        Self {
            writer: Mutex::new(writer),
            encoding,
        }
    }

    /// Send `control` once no other control is being sent.
    pub async fn send(&self, control: &Control) -> Result<()> {
        let mut writer = self.writer.lock().await;
        self.encoding.write(&mut *writer, control).await
    }
}
