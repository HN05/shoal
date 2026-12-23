use std::{
    collections::{HashMap, HashSet},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::{Result, bail};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::subscriptions::catch_up::Delivery;

use super::rows;
use crate::{Hub, log, time::UnixTime};

/// The machines whose push the hub takes: those it took a delivery of on
/// a stream that stays open. Their rows trail their views only by the
/// deliveries on the way.
#[derive(Debug, Default)]
pub(crate) struct Pushers {
    streams: Mutex<HashMap<MemberId, HashSet<u64>>>,
    next: AtomicU64,
}

impl Pushers {
    pub(crate) fn current(&self) -> HashSet<MemberId> {
        self.lock().keys().cloned().collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<MemberId, HashSet<u64>>> {
        self.streams.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One push stream of a machine, which counts the machine among the
/// [`Pushers`] from the first delivery the hub takes on it until it ends.
pub(crate) struct Pushing<'hub> {
    hub: &'hub Hub,
    machine: MemberId,
    token: u64,
    counted: bool,
}

impl Hub {
    pub(crate) fn pushing(&self, machine: MemberId) -> Pushing<'_> {
        let token = self.pushers.next.fetch_add(1, Ordering::Relaxed);
        Pushing {
            hub: self,
            machine,
            token,
            counted: false,
        }
    }

    /// Record that the rows of every machine the hub takes the push of
    /// hold its view now. Followers list the time only once the machine is
    /// away, so this wakes none of them.
    pub(crate) async fn mark_pushers_current(&self) -> Result<()> {
        let pushers = self.pushers.current();
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| {
                for machine in &pushers {
                    rows::mark_current(tx, machine, now);
                }
                Ok(())
            })
            .await
    }
}

impl Pushing<'_> {
    /// Take the machine's pushed `delivery` into the rows.
    pub(crate) async fn take(&mut self, delivery: Delivery) -> Result<()> {
        let taken = self.hub.take_delivery(delivery).await?;
        if !taken.continues() {
            bail!("the delivery does not continue the records the replica holds");
        }
        self.taken();
        Ok(())
    }

    fn taken(&mut self) {
        if self.counted {
            return;
        }
        self.counted = true;
        let mut streams = self.hub.pushers.lock();
        let tokens = streams.entry(self.machine.clone()).or_default();
        let first = tokens.is_empty();
        tokens.insert(self.token);
        drop(streams);
        if first {
            self.hub.replica_changed();
        }
    }

    /// End the stream, recording that the rows held the machine's view
    /// until now before followers hear that it ended.
    pub(crate) async fn end(self) {
        if !self.counted {
            return;
        }
        let (machine, now) = (self.machine.clone(), UnixTime::now());
        let marked = (self.hub.store).write(move |tx| {
            rows::mark_current(tx, &machine, now);
            Ok(())
        });
        if let Err(error) = marked.await {
            let machine = &self.machine;
            log!("hub: could not record until when the replica held {machine}: {error:#}");
        }
    }
}

impl Drop for Pushing<'_> {
    fn drop(&mut self) {
        let mut streams = self.hub.pushers.lock();
        let Some(tokens) = streams.get_mut(&self.machine) else {
            return;
        };
        if !(self.counted && tokens.remove(&self.token) && tokens.is_empty()) {
            return;
        }
        streams.remove(&self.machine);
        drop(streams);
        self.hub.replica_changed();
    }
}

#[cfg(test)]
mod tests;
