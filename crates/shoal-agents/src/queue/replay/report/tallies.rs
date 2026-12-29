use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::Duration,
};

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::{rank::Tier, time::UnixTime};

use super::bookings::{Behind, Bookings, HeldBehind, HeldUp, Slips};
use super::usage::{Shares, UsageTally};
use super::{
    CommandForecasts, Grouped, Overruns, ProtectionStops, Ratios, Report, Room, Stats, Waits, label,
};
use crate::model::HeldBy;
use crate::queue::replay::Arrival;
use crate::queue::waits::{WaitKind, WaitReason};

/// The later peers that started before a build.
#[derive(Debug, Default)]
struct Passed {
    /// When each did.
    by: HashMap<QueueEntryId, UnixTime>,
    /// Those that held the memory it could have started in.
    in_its_room: HashSet<QueueEntryId>,
    /// How long they did.
    held_up: Duration,
}

#[derive(Debug)]
pub(in crate::queue::replay) struct Tallies {
    start: UnixTime,
    waits: Vec<(Tier, WaitKind, Duration)>,
    held: BTreeMap<WaitReason, Duration>,
    /// The work a pass booked a start for, each with the first time one
    /// named.
    booked: HashMap<QueueEntryId, Option<UnixTime>>,
    booked_waits: Vec<u64>,
    /// The seconds booked work started past the first time named for it.
    slips: Vec<u64>,
    /// The later peers that started before each waiting build so far.
    passed: HashMap<QueueEntryId, Passed>,
    /// Those that did before each build that started.
    overtaken: Vec<Passed>,
    behind: BTreeMap<Behind, HeldBehind>,
    pub(in crate::queue::replay) finished: usize,
    pub(in crate::queue::replay) pauses: usize,
    pub(in crate::queue::replay) stops: usize,
    pub(in crate::queue::replay) oom_kills: usize,
    pub(in crate::queue::replay) too_large: usize,
    lost: Duration,
    foreseen_stops: usize,
    protection: ProtectionStops,
    stopped_at: HashMap<QueueEntryId, Vec<Option<u64>>>,
    overran: HashSet<QueueEntryId>,
    overrun: u128,
    past_ram: u128,
    idle: u128,
    idled_beside_waits: Duration,
    /// How long it has idled so since a build last ran.
    idling: Duration,
    usage: UsageTally,
    room: BTreeMap<WaitKind, Room>,
    held_beside_idle_cores: BTreeMap<WaitReason, Duration>,
    cores_beside_waits: (u128, u128),
    completions: Vec<(WaitKind, u64)>,
    slowdowns: Vec<(WaitKind, f64)>,
    last_end: Option<UnixTime>,
    pub(in crate::queue::replay) command_forecasts: CommandForecasts,
}

#[derive(Debug, Default)]
pub(in crate::queue::replay) struct Left {
    pub unstarted: usize,
    pub unended: usize,
    pub without_curve: usize,
}

impl Tallies {
    pub(in crate::queue::replay) fn new(start: UnixTime) -> Self {
        Self {
            start,
            waits: Vec::new(),
            held: BTreeMap::new(),
            booked: HashMap::new(),
            booked_waits: Vec::new(),
            slips: Vec::new(),
            passed: HashMap::new(),
            overtaken: Vec::new(),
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
            idled_beside_waits: Duration::ZERO,
            idling: Duration::ZERO,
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

    pub(in crate::queue::replay) fn lost(&mut self, ran: Duration, foreseen: bool) {
        self.lost += ran;
        self.foreseen_stops += usize::from(foreseen);
    }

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

    pub(in crate::queue::replay) fn overran(
        &mut self,
        id: &QueueEntryId,
        over: u64,
        step: Duration,
    ) {
        self.overran.insert(id.clone());
        self.overrun += u128::from(over) * u128::from(step.as_secs());
    }

    pub(in crate::queue::replay) fn past_ram(&mut self, bytes: u64, step: Duration) {
        self.past_ram += u128::from(bytes) * u128::from(step.as_secs());
    }

    pub(in crate::queue::replay) fn waited(&mut self, waited: (Tier, WaitKind, Duration)) {
        self.waits.push(waited);
    }

    pub(in crate::queue::replay) fn held(&mut self, reason: WaitReason, step: Duration) {
        *self.held.entry(reason).or_default() += step;
    }

    pub(in crate::queue::replay) fn started(
        &mut self,
        id: &QueueEntryId,
        now: UnixTime,
        waited: Duration,
    ) {
        let Some(first) = self.booked.get(id) else {
            return;
        };
        self.booked_waits.push(waited.as_secs());
        let slip = first.map(|first| now.duration_since(first).as_secs());
        self.slips.extend(slip);
    }

    /// Count the first start of the build `id`, ahead of the waiting builds
    /// `passed`, which arrived before it with its priority and tier.
    pub(in crate::queue::replay) fn build_started(
        &mut self,
        id: &QueueEntryId,
        now: UnixTime,
        passed: impl IntoIterator<Item = QueueEntryId>,
    ) {
        for passed in passed {
            let passed = self.passed.entry(passed).or_default();
            passed.by.insert(id.clone(), now);
        }
        let mut before = self.passed.remove(id).unwrap_or_default();
        before.by.retain(|_, started| *started < now);
        self.overtaken.push(before);
    }

    /// The later peers that started before the waiting build `id`.
    pub(in crate::queue::replay) fn passed(
        &self,
        id: &QueueEntryId,
    ) -> Option<&HashMap<QueueEntryId, UnixTime>> {
        self.passed.get(id).map(|passed| &passed.by)
    }

    /// Count the later peers `by` holding for `step` the memory that `id`
    /// could have started in.
    pub(in crate::queue::replay) fn held_up(
        &mut self,
        id: &QueueEntryId,
        by: Vec<QueueEntryId>,
        step: Duration,
    ) {
        let passed = self.passed.entry(id.clone()).or_default();
        passed.in_its_room.extend(by);
        passed.held_up += step;
    }

    pub(in crate::queue::replay) fn held_by(
        &mut self,
        id: &QueueEntryId,
        held: &HeldBy,
        (now, step): (UnixTime, Duration),
        with_room: bool,
    ) {
        if let HeldBy::Booked { at, .. } = held {
            let first = self.booked.entry(id.clone()).or_default();
            *first = first.or(*at);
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

    /// Count `step` as idle beside a waiting build once a build runs again. A
    /// build that no policy can run would otherwise count until the replay
    /// ends.
    pub(in crate::queue::replay) fn idled_beside_waits(&mut self, step: Duration) {
        self.idling += step;
    }

    pub(in crate::queue::replay) fn ran_builds(&mut self) {
        self.idled_beside_waits += std::mem::take(&mut self.idling);
    }

    pub(in crate::queue::replay) fn idle(&mut self, free: u64, step: Duration) {
        self.idle += u128::from(free) * u128::from(step.as_secs());
    }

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

    pub(in crate::queue::replay) fn cores_beside_waits(
        &mut self,
        (idle, capacity): (u64, u64),
        step: Duration,
    ) {
        let seconds = u128::from(step.as_secs());
        self.cores_beside_waits.0 += u128::from(idle) * seconds;
        self.cores_beside_waits.1 += u128::from(capacity) * seconds;
    }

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

    pub(in crate::queue::replay) fn report(self, end: UnixTime, left: Left) -> Report {
        let room = Grouped {
            overall: (!self.room.is_empty()).then(|| self.room.values().copied().sum()),
            by_kind: self.room,
        };
        Report {
            waits: Waits::of(self.waits, self.held),
            bookings: Bookings {
                booked: (!self.booked_waits.is_empty()).then(|| Stats::of(self.booked_waits)),
                slips: Slips::of(self.slips),
                overtaken: (!self.overtaken.is_empty()).then(|| {
                    Stats::of(
                        (self.overtaken.iter())
                            .map(|passed| passed.by.len() as u64)
                            .collect(),
                    )
                }),
                held_up: HeldUp::of(
                    (self.overtaken.iter())
                        .filter(|passed| !passed.in_its_room.is_empty())
                        .map(|passed| (passed.in_its_room.len(), passed.held_up)),
                ),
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
            idled_beside_waits: self.idled_beside_waits.as_secs(),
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
