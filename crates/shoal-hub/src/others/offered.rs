use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    model::Space,
    subscriptions::{
        changes::{Changes, Member},
        records::{Record, RecordKey},
        replica::{CopyKey, Every, Replica},
    },
};
use shoal_replica::session::{Freshness, Session};
use tokio::sync::{broadcast, watch};

use crate::{Hub, space_outlines::SpaceOutline, time::UnixTime};

/// How many changes a reader may fall behind before it compares what it
/// holds with the records instead.
const KEPT_CHANGES: usize = 256;

/// The other machines' records as of one step of this machine's replica,
/// for reading only: a stale record never says where a request goes.
#[derive(Debug, Clone, Default)]
pub struct OtherRecords {
    records: Replica,
    /// The spaces of each machine whose records it does not hold.
    outlines: Arc<BTreeMap<MemberId, Vec<SpaceOutline>>>,
    machines: BTreeMap<MemberId, Option<Freshness>>,
}

/// A space of another machine, as the machine that has it last told it.
#[derive(Debug, Clone, Copy)]
pub struct OtherSpace<'a> {
    pub machine: &'a MemberId,
    pub copy: SpaceCopy<'a>,
}

#[derive(Debug, Clone, Copy)]
pub enum SpaceCopy<'a> {
    Record(&'a Space),
    /// All that is left of a record another release wrote, until its
    /// machine sends it anew.
    Outline(&'a SpaceOutline),
}

impl<'a> SpaceCopy<'a> {
    pub fn id(self) -> &'a SpaceId {
        match self {
            Self::Record(space) => &space.id,
            Self::Outline(outline) => &outline.id,
        }
    }
}

impl OtherRecords {
    pub(super) fn new(
        records: Replica,
        outlines: Arc<BTreeMap<MemberId, Vec<SpaceOutline>>>,
        session: &Session,
    ) -> Self {
        let machines = (session.machines())
            .filter_map(|(machine, freshness)| Some((machine?.clone(), freshness)))
            .collect();
        Self {
            records,
            outlines,
            machines,
        }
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

    /// Each space of the other machines once, though several machines tell
    /// of a space that moved away while its old machine was offline. The
    /// machine whose records are the most current has it, and any record
    /// says more than an outline.
    pub fn spaces(&self) -> impl Iterator<Item = OtherSpace<'_>> {
        let mut spaces: BTreeMap<&SpaceId, OtherSpace<'_>> = BTreeMap::new();
        for space in self.told() {
            let known = spaces.entry(space.copy.id()).or_insert(space);
            if self.rank(space) > self.rank(*known) {
                *known = space;
            }
        }
        spaces.into_values()
    }

    /// Every record and outline of a space.
    fn told(&self) -> impl Iterator<Item = OtherSpace<'_>> {
        let records = (self.machines.keys()).flat_map(|machine| {
            let members = self.records.members_of(Some(machine));
            members.filter_map(move |member| match &member.record {
                Record::Space(record) => Some(OtherSpace {
                    machine,
                    copy: SpaceCopy::Record(&record.space),
                }),
                _ => None,
            })
        });
        let outlines = (self.outlines.iter()).flat_map(|(machine, outlines)| {
            outlines.iter().map(move |outline| OtherSpace {
                machine,
                copy: SpaceCopy::Outline(outline),
            })
        });
        records.chain(outlines)
    }

    /// How well `space` tells where the space is now, higher being better.
    fn rank(&self, space: OtherSpace<'_>) -> (bool, bool, Option<UnixTime>) {
        let (current, last_current) = match self.machines.get(space.machine).copied().flatten() {
            Some(Freshness::Current) => (true, None),
            Some(Freshness::Stale { last_current }) => (false, Some(last_current)),
            None => (false, None),
        };
        let record = matches!(space.copy, SpaceCopy::Record(_));
        (record, current, last_current)
    }
}

/// A step that changed the other machines' records, their outlines or how
/// current they are.
#[derive(Debug, Clone)]
pub struct OthersChange {
    /// What changed of the records alone.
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
        let known = (self.current.borrow().as_ref()).is_some_and(|current| {
            current.machines == records.machines && current.outlines == records.outlines
        });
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
