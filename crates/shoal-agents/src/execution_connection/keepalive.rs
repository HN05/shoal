//! Keepalives that tell a wrapper the daemon is still at work on what the
//! wrapper waits for, so a busy daemon is not taken for a hung one.
use std::future::Future;

use tokio::{net::UnixStream, time::Instant};

use super::Controls;
use crate::protocol::{self, Body, Control, Response, timing};

/// What sends a wrapper keepalives.
pub trait Keepalive: Send {
    /// Send the wrapper one keepalive, returning whether it still listened.
    fn keepalive(&mut self) -> impl Future<Output = bool> + Send;
}

/// The keepalives of the wrapper's request `request_id`, while the daemon
/// prepares the reply to it.
pub struct Replying<'a> {
    pub stream: &'a mut UnixStream,
    pub request_id: u64,
}

impl Keepalive for Replying<'_> {
    async fn keepalive(&mut self) -> bool {
        let keepalive = Response::new(self.request_id, Body::Keepalive);
        protocol::write(self.stream, &keepalive).await.is_ok()
    }
}

/// The keepalives of a connected execution, between its other controls.
impl Keepalive for &Controls {
    async fn keepalive(&mut self) -> bool {
        self.send(&Control::Keepalive).await.is_ok()
    }
}

/// Run `work`, sending the wrapper a keepalive each
/// [`timing::EXECUTION_KEEPALIVE`] until it ends or the wrapper no longer
/// listens. Returns what `work` returned and whether the wrapper still
/// listened to the last keepalive.
pub async fn keeping_alive<T>(
    work: impl Future<Output = T>,
    mut keepalives: impl Keepalive,
) -> (T, bool) {
    let interval = timing::EXECUTION_KEEPALIVE;
    let mut ticks = tokio::time::interval_at(Instant::now() + interval, interval);
    let mut listening = true;
    tokio::pin!(work);
    loop {
        tokio::select! {
            done = &mut work => return (done, listening),
            _ = ticks.tick(), if listening => listening = keepalives.keepalive().await,
        }
    }
}

#[cfg(test)]
mod tests;
