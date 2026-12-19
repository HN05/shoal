use std::{
    collections::{BTreeMap, HashMap},
    time::Duration,
};

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::{rank::Tier, time::UnixTime};

use super::usage::{Shares, UsageTally};
use super::{Grouped, ProtectionStops, Ratios, Report, Room, Stats, Waits, label};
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
    usage: UsageTally,
    room: BTreeMap<WaitKind, Room>,
    /// How long each piece of work that ended took from its arrival.
    completions: Vec<(WaitKind, u64)>,
    /// How long each run with a curve that ended ran against its recorded
    /// duration.
    slowdowns: Vec<(WaitKind, f64)>,
    last_end: Option<UnixTime>,
}

impl Tallies {
    /// Tallies from `start`, of a machine whose admission reads its CPU
    /// where `reads_cpu`.
    pub(in crate::queue::replay) fn new(start: UnixTime, reads_cpu: bool) -> Self {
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
            usage: UsageTally::new(reads_cpu),
            room: BTreeMap::new(),
            completions: Vec::new(),
            slowdowns: Vec::new(),
            last_end: None,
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

    /// Count `step` that waiting work of `kind` spent while idle cores had
    /// room for it where `cpu`, none without a CPU, and free memory where
    /// `memory`.
    pub(in crate::queue::replay) fn waited_with_room(
        &mut self,
        kind: WaitKind,
        step: Duration,
        (cpu, memory): (Option<bool>, bool),
    ) {
        let room = self.room.entry(kind).or_default();
        let seconds = |fits: bool| if fits { step.as_secs() } else { 0 };
        room.cpu = cpu.map(|cpu| room.cpu.unwrap_or(0) + seconds(cpu));
        room.memory += seconds(memory);
    }

    /// Count what the work used of the cores and memory over `step` from
    /// `at`: `overall`, and each kind's share.
    pub(in crate::queue::replay) fn used(
        &mut self,
        at: UnixTime,
        step: Duration,
        overall: Shares,
        by_kind: BTreeMap<WaitKind, Shares>,
    ) {
        let elapsed = at.duration_since(self.start);
        self.usage.count(elapsed, step, overall, by_kind);
    }

    /// Count the end at `ended` of work of `kind` that arrived at
    /// `arrived`, which ran `slowdown` times its recorded duration where
    /// the CPU paced it.
    pub(in crate::queue::replay) fn ended(
        &mut self,
        kind: WaitKind,
        (arrived, ended): (UnixTime, UnixTime),
        slowdown: Option<f64>,
    ) {
        self.completions
            .push((kind, ended.duration_since(arrived).as_secs()));
        if let Some(slowdown) = slowdown {
            self.slowdowns.push((kind, slowdown));
        }
        self.last_end = self.last_end.max(Some(ended));
    }

    /// The report of a replay that ended at `end`, with `unstarted` work
    /// and `without_curve` runs at their recorded durations.
    pub(in crate::queue::replay) fn report(
        self,
        end: UnixTime,
        (unstarted, without_curve): (usize, usize),
    ) -> Report {
        let room = Grouped {
            overall: (!self.room.is_empty()).then(|| self.room.values().copied().sum()),
            by_kind: self.room,
        };
        Report {
            waits: Waits::of(self.waits, self.held),
            seconds: end.duration_since(self.start).as_secs(),
            makespan: (self.last_end).map(|last| last.duration_since(self.start).as_secs()),
            finished: self.finished,
            pauses: self.pauses,
            stops: self.stops,
            protection: self.protection,
            idle_memory: self.idle,
            unstarted,
            without_curve,
            usage: self.usage.usage(),
            waited_with_room: room,
            completion: Grouped::of(self.completions, Stats::of),
            slowdown: Grouped::of(self.slowdowns, Ratios::of),
        }
    }
}
