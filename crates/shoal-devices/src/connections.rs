use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use shoal_core::refusal::{Reason, Refusal};
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::{
    devices::{CheckedAccess, ConnectionKey},
    time::UnixTime,
};
use tokio::{sync::watch, time::Instant};

/// The device connections the gateway relays to this daemon, each open
/// until its access token expires unless the gateway renews it.
#[derive(Default)]
pub struct Connections(Arc<Mutex<HashMap<ConnectionKey, Open>>>);

struct Open {
    device: DeviceId,
    deadline: watch::Sender<Instant>,
}

/// A connection open under its key, until it is dropped.
pub struct OpenConnection {
    key: ConnectionKey,
    deadline: watch::Receiver<Instant>,
    connections: Arc<Mutex<HashMap<ConnectionKey, Open>>>,
}

impl Connections {
    /// Open `key` for the device `checked` names, until its token expires.
    /// A key that is open already is refused: the gateway gives each
    /// connection its own.
    pub fn open(&self, key: ConnectionKey, checked: &CheckedAccess) -> Result<OpenConnection> {
        let mut open = self.0.lock().unwrap();
        if open.contains_key(&key) {
            let message = format!("the gateway's connection {key} is open already");
            return Err(Refusal::new(Reason::NotReady, message).into());
        }
        let (deadline, receiver) = watch::channel(deadline_of(checked));
        let device = checked.device.id.clone();
        open.insert(key.clone(), Open { device, deadline });
        Ok(OpenConnection {
            key,
            deadline: receiver,
            connections: self.0.clone(),
        })
    }

    /// Keep `key` open until the token `checked` stands for expires,
    /// refused for a connection that is not open or that another device
    /// opened.
    pub fn renew(&self, key: &ConnectionKey, checked: &CheckedAccess) -> Result<()> {
        let open = self.0.lock().unwrap();
        let open = open
            .get(key)
            .filter(|open| open.device == checked.device.id);
        let Some(open) = open else {
            let message = format!("the device has no open connection {key} to renew");
            return Err(Refusal::new(Reason::NotFound, message).into());
        };
        open.deadline.send_replace(deadline_of(checked));
        Ok(())
    }
}

impl OpenConnection {
    /// Wait until the connection's latest token expires.
    pub async fn expired(&mut self) {
        loop {
            let deadline = *self.deadline.borrow_and_update();
            tokio::select! {
                () = tokio::time::sleep_until(deadline) => {
                    // A renewal may have come as the old deadline passed.
                    if !self.deadline.has_changed().unwrap_or(false) {
                        return;
                    }
                }
                changed = self.deadline.changed() => {
                    if changed.is_err() {
                        return std::future::pending().await;
                    }
                }
            }
        }
    }
}

/// When the token `checked` stands for expires, on the clock timers read.
fn deadline_of(checked: &CheckedAccess) -> Instant {
    Instant::now() + checked.expires_at.duration_since(UnixTime::now())
}

impl Drop for OpenConnection {
    fn drop(&mut self) {
        self.connections.lock().unwrap().remove(&self.key);
    }
}

#[cfg(test)]
mod tests;
