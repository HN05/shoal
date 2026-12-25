//! A wrapper would otherwise take a busy daemon for a hung one.
use std::future::Future;

use tokio::{net::UnixStream, time::Instant};

use super::Controls;
use crate::protocol::{self, Body, Control, Response, timing};

pub trait Keepalive: Send {
    fn keepalive(&mut self) -> impl Future<Output = bool> + Send;
}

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

impl Keepalive for &Controls {
    async fn keepalive(&mut self) -> bool {
        self.send(&Control::Keepalive).await.is_ok()
    }
}

/// Returns also whether the wrapper still listened to the last keepalive.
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
