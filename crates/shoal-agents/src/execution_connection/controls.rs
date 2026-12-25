//! Each control goes out whole, never between the bytes of another.
use anyhow::Result;
use tokio::{net::unix::OwnedWriteHalf, sync::Mutex};

use crate::protocol::{self, Control};

pub struct Controls {
    writer: Mutex<OwnedWriteHalf>,
}

impl Controls {
    pub fn new(writer: OwnedWriteHalf) -> Self {
        Self {
            writer: Mutex::new(writer),
        }
    }

    pub async fn send(&self, control: &Control) -> Result<()> {
        let mut writer = self.writer.lock().await;
        protocol::write(&mut *writer, control).await
    }
}
