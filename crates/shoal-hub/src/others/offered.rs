use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

use shoal_ids::member_ids::MemberId;
use shoal_protocol::subscriptions::{
    changes::{Changes, Member},
    records::RecordKey,
    replica::{CopyKey, Every, Replica},
};
use shoal_replica::session::{Freshness, Session};
use tokio::sync::{broadcast, watch};

use crate::Hub;

/// How many changes a reader may fall behind before it compares what it
/// holds with the records instead.
const KEPT_CHANGES: usize = 256;

/// The other machines' records as of one step of this machine's replica,
/// for reading only: a stale record never says where a request goes.
#[derive(Debug, Clone, Default)]
pub struct OtherRecords {
    records: Replica,
    machines: BTreeMap<MemberId, Option<Freshness>>,
}

impl OtherRecords {
    pub(super) fn new(records: Replica, session: &Session) -> Self {
        let machines = (session.machines())
            .filter_map(|(machine, freshness)| Some((machine?.clone(), freshness)))
            .collect();
        Self { records, machines }
    }

    /// Every other machine of the network with how current its records are,
    /// or none while none of them arrived yet.
    pub fn machines(&self) -> impl Iterator<Item = (&MemberId, Option<Freshness>)> {
        (self.machines.iter()).map(|(machine, freshness)| (machine, *freshness))
    }

    pub fn records(&self) -> &Replica {
        &self.records
    }

    /// Each machine's copy of the record another one names as `key`. A
    /// reference without a copy is unresolved: its record may be on a
    /// machine this one has yet to catch up with.
    pub fn copies(&self, key: &RecordKey) -> impl Iterator<Item = (&MemberId, &Member)> {
        (self.machines.keys()).filter_map(move |machine| {
            let copy = CopyKey::new(Some(machine), key.clone());
            Some((machine, self.records.get(&copy)?))
        })
    }
}

/// A step that changed the other machines' records or how current they
/// are.
#[derive(Debug, Clone)]
pub struct OthersChange {
    pub changes: Vec<Changes>,
    pub records: Arc<OtherRecords>,
}

/// The records this machine offers its readers.
pub(crate) struct Offered {
    /// None until the daemon read its store.
    current: watch::Sender<Option<Arc<OtherRecords>>>,
    changes: broadcast::Sender<OthersChange>,
    /// Held across a change of both, so a reader that starts between them
    /// misses none.
    offering: Mutex<()>,
}

impl Default for Offered {
    fn default() -> Self {
        Self {
            current: watch::Sender::default(),
            changes: broadcast::channel(KEPT_CHANGES).0,
            offering: Mutex::default(),
        }
    }
}

impl Offered {
    /// Offer `records`, which `changes` made of the last ones.
    pub(super) fn offer(&self, records: OtherRecords, changes: &[Changes]) {
        let changes: Vec<Changes> = (changes.iter())
            .filter(|batch| !batch.changes.is_empty())
            .cloned()
            .collect();
        let _offering = self.offering();
        let known = (self.current.borrow().as_ref())
            .is_some_and(|current| current.machines == records.machines);
        if known && changes.is_empty() {
            return;
        }
        let records = Arc::new(records);
        self.current.send_replace(Some(records.clone()));
        let _ = self.changes.send(OthersChange { changes, records });
    }

    /// Offer `records` in place of whatever was offered.
    pub(super) fn offer_whole(&self, records: OtherRecords) {
        let mut replaced = (self.current.borrow().as_ref())
            .map(|current| current.records.clone())
            .unwrap_or_default();
        let changes = replaced.resync(&records.records, &Every);
        self.offer(records, &changes);
    }

    fn offering(&self) -> std::sync::MutexGuard<'_, ()> {
        self.offering.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn current(&self) -> Arc<OtherRecords> {
        let mut current = self.current.subscribe();
        loop {
            if let Some(records) = current.borrow_and_update().clone() {
                return records;
            }
            // The sender lives as long as the hub, which the reader borrows.
            let _ = current.changed().await;
        }
    }

    async fn follow(&self) -> (Arc<OtherRecords>, broadcast::Receiver<OthersChange>) {
        let first = self.current().await;
        let _offering = self.offering();
        let current = self.current.borrow().clone();
        (current.unwrap_or(first), self.changes.subscribe())
    }
}

impl Hub {
    /// The other machines' records this machine holds, once it read its
    /// store.
    pub async fn other_records(&self) -> Arc<OtherRecords> {
        self.others.current().await
    }

    /// The other machines' records, and each later change of them. A reader
    /// that falls behind takes [`Self::other_records`] and compares.
    pub async fn follow_other_records(
        &self,
    ) -> (Arc<OtherRecords>, broadcast::Receiver<OthersChange>) {
        self.others.follow().await
    }
}

#[cfg(test)]
mod tests;
