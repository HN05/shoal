use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::Duration,
};

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::{rank::Tier, time::UnixTime};

use super::bookings::{Behind, Bookings, HeldBehind};
use super::usage::{Shares, UsageTally};
use super::{
    CommandForecasts, Grouped, Overruns, ProtectionStops, Ratios, Report, Room, Stats, Waits, label,
};
use crate::model::HeldBy;
use crate::queue::replay::Arrival;
use crate::queue::waits::{WaitKind, WaitReason};

/// What a replay counts as it runs.
#[derive(Debug)]
pub(in crate::queue::replay) struct Tallies {
    start: UnixTime,
    waits: Vec<(Tier, WaitKind, Duration)>,
    held: BTreeMap<WaitReason, Duration>,
    /// The work a pass booked a start for.
    booked: HashSet<QueueEntryId>,
    /// The waits of the booked work that started.
    booked_waits: Vec<u64>,
    behind: BTreeMap<Behind, HeldBehind>,
    pub(in crate::queue::replay) finished: usize,
    pub(in crate::queue::replay) pauses: usize,
    pub(in crate::queue::replay) stops: usize,
    pub(in crate::queue::replay) oom_kills: usize,
    /// The builds that failed as larger than the machine.
    pub(in crate::queue::replay) too_large: usize,
    /// The time stopped and killed runs had run, which they ran again.
    lost: Duration,
    /// The stops of runs whose start the estimates spoke against.
    foreseen_stops: usize,
    protection: ProtectionStops,
    /// The estimates protection stopped each piece of work at.
    stopped_at: HashMap<QueueEntryId, Vec<Option<u64>>>,
    /// The runs that held more than admission counted them at.
    overran: HashSet<QueueEntryId>,
    /// The byte-seconds they held beyond it.
    overrun: u128,
    past_ram: u128,
    idle: u128,
    usage: UsageTally,
    room: BTreeMap<WaitKind, Room>,
    /// How long each reason held work while idle cores had room for it.
    held_beside_idle_cores: BTreeMap<WaitReason, Duration>,
    /// The millicore-seconds idle cores could have given waiting work, and
    /// those the cores had in all.
    cores_beside_waits: (u128, u128),
    /// How long each piece of work that ended took from its arrival.
    completions: Vec<(WaitKind, u64)>,
    /// How long each run with a curve that ended ran against its recorded
    /// duration.
    slowdowns: Vec<(WaitKind, f64)>,
    last_end: Option<UnixTime>,
    pub(in crate::queue::replay) command_forecasts: CommandForecasts,
}

/// What the machine counts of its work once the replay ends.
#[derive(Debug, Default)]
pub(in crate::queue::replay) struct Left {
    pub unstarted: usize,
    pub unended: usize,
    pub without_curve: usize,
}

impl Tallies {
    /// Tallies from `start`.
    pub(in crate::queue::replay) fn new(start: UnixTime) -> Self {
        Self {
            start,
            waits: Vec::new(),
            held: BTreeMap::new(),
            booked: HashSet::new(),
            booked_waits: Vec::new(),
            behind: BTreeMap::new(),
            finished: 0,
            pauses: 0,
            stops: 0,
            oom_kills: 0,
            too_large: 0,
            lost: Duration::ZERO,
            foreseen_stops: 0,
            protection: ProtectionStops::default(),
            stopped_at: HashMap::new(),
            overran: HashSet::new(),
            overrun: 0,
            past_ram: 0,
            idle: 0,
            usage: UsageTally::default(),
            room: BTreeMap::new(),
            held_beside_idle_cores: BTreeMap::new(),
            cores_beside_waits: (0, 0),
            completions: Vec::new(),
            slowdowns: Vec::new(),
            last_end: None,
            command_forecasts: CommandForecasts::default(),
        }
    }

    /// Count a stop of work that `ran` for as long, which it runs again,
    /// and which the estimates had `foreseen` as it started.
    pub(in crate::queue::replay) fn lost(&mut self, ran: Duration, foreseen: bool) {
        self.lost += ran;
        self.foreseen_stops += usize::from(foreseen);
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

    /// Count the run `id` holding `over` bytes beyond what admission
    /// counted it at for `step`.
    pub(in crate::queue::replay) fn overran(
        &mut self,
        id: &QueueEntryId,
        over: u64,
        step: Duration,
    ) {
        self.overran.insert(id.clone());
        self.overrun += u128::from(over) * u128::from(step.as_secs());
    }

    /// Count `bytes` the running work and growth outside it held past RAM
    /// for `step`.
    pub(in crate::queue::replay) fn past_ram(&mut self, bytes: u64, step: Duration) {
        self.past_ram += u128::from(bytes) * u128::from(step.as_secs());
    }

    /// Count the wait of work of a tier and kind that started.
    pub(in crate::queue::replay) fn waited(&mut self, waited: (Tier, WaitKind, Duration)) {
        self.waits.push(waited);
    }

    /// Count `reason` holding back a waiting entry for `step`.
    pub(in crate::queue::replay) fn held(&mut self, reason: WaitReason, step: Duration) {
        *self.held.entry(reason).or_default() += step;
    }

    /// Count the start of `id` after it waited `waited`, where a pass
    /// booked it.
    pub(in crate::queue::replay) fn started(&mut self, id: &QueueEntryId, waited: Duration) {
        if self.booked.contains(id) {
            self.booked_waits.push(waited.as_secs());
        }
    }

    /// Count `id` held by `held` for `step` at a pass at `now`, while free
    /// memory had room for it where `with_room`: as work the pass booked,
    /// or as work behind a booked build.
    pub(in crate::queue::replay) fn held_by(
        &mut self,
        id: &QueueEntryId,
        held: &HeldBy,
        (now, step): (UnixTime, Duration),
        with_room: bool,
    ) {
        if let HeldBy::Booked { .. } = held {
            self.booked.insert(id.clone());
        }
        let Some(behind) = Behind::of(held, now) else {
            return;
        };
        let held = self.behind.entry(behind).or_default();
        held.seconds += step.as_secs();
        if with_room {
            held.with_room += step.as_secs();
        }
    }

    /// Count `free` bytes left idle for `step` while work waited for
    /// memory.
    pub(in crate::queue::replay) fn idle(&mut self, free: u64, step: Duration) {
        self.idle += u128::from(free) * u128::from(step.as_secs());
    }

    /// Count `step` that waiting work of `kind`, held by `reason`, spent
    /// while idle cores had room for it where `cpu`, and free memory where
    /// `memory`.
    pub(in crate::queue::replay) fn waited_with_room(
        &mut self,
        (kind, reason): (WaitKind, WaitReason),
        step: Duration,
        (cpu, memory): (bool, bool),
    ) {
        if cpu {
            *self.held_beside_idle_cores.entry(reason).or_default() += step;
        }
        let room = self.room.entry(kind).or_default();
        let seconds = |fits: bool| if fits { step.as_secs() } else { 0 };
        room.cpu += seconds(cpu);
        room.memory += seconds(memory);
    }

    /// Count, over `step`, the `idle` millicores that waiting work could
    /// have used of the `capacity` of the cores.
    pub(in crate::queue::replay) fn cores_beside_waits(
        &mut self,
        (idle, capacity): (u64, u64),
        step: Duration,
    ) {
        let seconds = u128::from(step.as_secs());
        self.cores_beside_waits.0 += u128::from(idle) * seconds;
        self.cores_beside_waits.1 += u128::from(capacity) * seconds;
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

    /// The report of a replay that ended at `end` and left `left`.
    pub(in crate::queue::replay) fn report(self, end: UnixTime, left: Left) -> Report {
        let room = Grouped {
            overall: (!self.room.is_empty()).then(|| self.room.values().copied().sum()),
            by_kind: self.room,
        };
        Report {
            waits: Waits::of(self.waits, self.held),
            bookings: Bookings {
                booked: (!self.booked_waits.is_empty()).then(|| Stats::of(self.booked_waits)),
                behind: self.behind,
            },
            seconds: end.duration_since(self.start).as_secs(),
            makespan: (self.last_end).map(|last| last.duration_since(self.start).as_secs()),
            finished: self.finished,
            pauses: self.pauses,
            stops: self.stops,
            oom_kills: self.oom_kills,
            too_large: self.too_large,
            lost_seconds: self.lost.as_secs(),
            foreseen_stops: self.foreseen_stops,
            protection: self.protection,
            overruns: Overruns {
                runs: self.overran.len(),
                byte_seconds: self.overrun,
            },
            past_ram: self.past_ram,
            idle_memory: self.idle,
            unstarted: left.unstarted,
            unended: left.unended,
            without_curve: left.without_curve,
            usage: self.usage.usage(),
            waited_with_room: room,
            cores_idle_beside_waits: share(self.cores_beside_waits),
            held_beside_idle_cores: (self.held_beside_idle_cores.into_iter())
                .map(|(reason, held)| (reason, held.as_secs()))
                .collect(),
            completion_mean: mean_by_kind(&self.completions),
            completion: Grouped::of(self.completions, Stats::of),
            slowdown: Grouped::of(self.slowdowns, Ratios::of),
            command_forecasts: self.command_forecasts,
        }
    }
}

/// The mean seconds of each kind.
fn mean_by_kind(completions: &[(WaitKind, u64)]) -> BTreeMap<WaitKind, u64> {
    let mut sums: BTreeMap<WaitKind, (u64, u64)> = BTreeMap::new();
    for (kind, seconds) in completions {
        let (sum, count) = sums.entry(*kind).or_default();
        *sum += seconds;
        *count += 1;
    }
    (sums.into_iter())
        .map(|(kind, (sum, count))| (kind, sum / count))
        .collect()
}

fn share((part, whole): (u128, u128)) -> Option<f64> {
    (whole > 0).then(|| part as f64 / whole as f64)
}

#[cfg(test)]
mod tests;
