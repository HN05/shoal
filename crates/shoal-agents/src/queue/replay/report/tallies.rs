use std::{
    collections::{BTreeMap, HashMap},
    time::Duration,
};

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::{rank::Tier, time::UnixTime};

use super::{ProtectionStops, Report, Waits, label};
use crate::queue::replay::Arrival;
use crate::queue::waits::{WaitKind, WaitReason};

/// What a replay counts as it runs.
#[derive(Debug)]
pub(in crate::queue::replay) struct Tallies {
    start: UnixTime,
    waits: Vec<(Tier, WaitKind, Duration)>,
    held: BTreeMap<WaitReason, Duration>,
    pub(in crate::queue::replay) finished: usize,
    pub(in crate::queue::replay) pauses: usize,
    pub(in crate::queue::replay) stops: usize,
    protection: ProtectionStops,
    /// The estimates protection stopped each piece of work at.
    stopped_at: HashMap<QueueEntryId, Vec<Option<u64>>>,
    idle: u128,
}

impl Tallies {
    pub(in crate::queue::replay) fn new(start: UnixTime) -> Self {
        Self {
            start,
            waits: Vec::new(),
            held: BTreeMap::new(),
            finished: 0,
            pauses: 0,
            stops: 0,
            protection: ProtectionStops::default(),
            stopped_at: HashMap::new(),
            idle: 0,
        }
    }

    /// Count protection's stop of `arrival`, counted at `estimate`.
    pub(in crate::queue::replay) fn protection_stop(
        &mut self,
        arrival: &Arrival,
        estimate: Option<u64>,
    ) {
        let Some(run) = &arrival.run else {
            self.protection.agents += 1;
            return;
        };
        let overran = estimate.is_none_or(|estimate| arrival.peak > estimate);
        let earlier = self.stopped_at.entry(arrival.id.clone()).or_default();
        let repeated = overran && earlier.contains(&estimate);
        earlier.push(estimate);
        let key = self.protection.runs.entry(label(run)).or_default();
        key.stops += 1;
        key.repeated += usize::from(repeated);
    }

    /// Count the wait of work of a tier and kind that started.
    pub(in crate::queue::replay) fn waited(&mut self, waited: (Tier, WaitKind, Duration)) {
        self.waits.push(waited);
    }

    /// Count `reason` holding back a waiting entry for `step`.
    pub(in crate::queue::replay) fn held(&mut self, reason: WaitReason, step: Duration) {
        *self.held.entry(reason).or_default() += step;
    }

    /// Count `free` bytes left idle for `step` while work waited for
    /// memory.
    pub(in crate::queue::replay) fn idle(&mut self, free: u64, step: Duration) {
        self.idle += u128::from(free) * u128::from(step.as_secs());
    }

    /// The report of a replay that ended at `end`, with `unstarted` work.
    pub(in crate::queue::replay) fn report(self, end: UnixTime, unstarted: usize) -> Report {
        Report {
            waits: Waits::of(self.waits, self.held),
            seconds: end.duration_since(self.start).as_secs(),
            finished: self.finished,
            pauses: self.pauses,
            stops: self.stops,
            protection: self.protection,
            idle_memory: self.idle,
            unstarted,
        }
    }
}
