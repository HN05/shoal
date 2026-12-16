//! What a replay, or the recorded waits, show of a policy: how long work
//! waited by tier and kind and for what, how much ran, and what memory sat
//! free while work waited for it.
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write as _,
    time::Duration,
};

use serde::Serialize;
use shoal_daemon_base::run_usage::RunKey;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::{rank::Tier, time::UnixTime};

use super::{Arrival, RunOf};
use crate::queue::waits::{Started, WaitKind, WaitReason};

/// What a replay of recorded work showed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    pub waits: Waits,
    /// The seconds from the first arrival to the replay's end.
    pub seconds: u64,
    /// The runs that ended.
    pub finished: usize,
    /// The pauses higher-ranked work made commands take.
    pub pauses: usize,
    /// The commands stopped, by higher-ranked work or a pause that lasted
    /// too long, which ran again from their start.
    pub stops: usize,
    pub protection: ProtectionStops,
    /// The byte-seconds of memory left free while work waited for memory.
    pub idle_memory: u128,
    /// The work that never started before the replay ended.
    pub unstarted: usize,
}

/// What protection stopped because the running work held more memory than
/// the machine has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ProtectionStops {
    /// The stops of agents and reviews.
    pub agents: usize,
    /// The stops of CI jobs, commands and seed builds, by their key as
    /// `repository: key` names it.
    pub runs: BTreeMap<String, KeyStops>,
}

/// The protection stops of the runs of one key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct KeyStops {
    pub stops: usize,
    /// The stops of work that protection had stopped before at the same
    /// estimate, which its peak passes: the earlier stop taught its
    /// estimate nothing. A stop of work that fits its estimate, for what
    /// other work holds, counts as no repeat.
    pub repeated: usize,
}

impl ProtectionStops {
    pub fn stops(&self) -> usize {
        self.agents + self.runs.values().map(|key| key.stops).sum::<usize>()
    }

    pub fn repeated(&self) -> usize {
        self.runs.values().map(|key| key.repeated).sum()
    }

    /// The stops as lines for people to read.
    fn render(&self) -> String {
        let mut text = String::new();
        let _ = writeln!(
            text,
            "Protection stops    {} ({} at an unchanged estimate)",
            self.stops(),
            self.repeated()
        );
        if self.agents > 0 {
            let _ = writeln!(text, "  agents and reviews {}", self.agents);
        }
        for (key, stops) in &self.runs {
            let _ = writeln!(
                text,
                "  {key}: {} ({} repeated)",
                stops.stops, stops.repeated
            );
        }
        text
    }
}

/// How long work waited before it started, and what held it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Waits {
    /// By the tier the work had before it waited.
    pub by_tier: BTreeMap<Tier, WaitStats>,
    pub by_kind: BTreeMap<WaitKind, WaitStats>,
    /// The seconds waiting work spent held by each reason.
    pub held: BTreeMap<WaitReason, u64>,
}

/// The waits of a group of entries, in seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct WaitStats {
    pub count: usize,
    pub median: u64,
    pub p95: u64,
    pub max: u64,
}

impl WaitStats {
    /// The stats of `waits`, at least one.
    pub(super) fn of(mut waits: Vec<u64>) -> Self {
        waits.sort_unstable();
        let at = |share: f64| waits[((waits.len() - 1) as f64 * share).round() as usize];
        Self {
            count: waits.len(),
            median: at(0.5),
            p95: at(0.95),
            max: waits[waits.len() - 1],
        }
    }
}

impl Waits {
    /// The waits of the entries `started` records, each by the tier it had
    /// before it took rank from other work, or `new` without a rank.
    pub fn recorded(started: &[Started]) -> Self {
        let waits = started.iter().map(|started| {
            let wait = &started.wait;
            let tier = wait.rank.map_or(Tier::New, |rank| rank.base);
            (tier, wait.kind, started.at.duration_since(wait.queued_at))
        });
        let held = (started.iter())
            .flat_map(|started| &started.wait.holds)
            .map(|hold| (hold.reason, Duration::from_secs(hold.seconds)));
        Self::of(waits, held)
    }

    /// The waits of entries of a tier and kind each, and how long each
    /// reason held them.
    fn of(
        waits: impl IntoIterator<Item = (Tier, WaitKind, Duration)>,
        held: impl IntoIterator<Item = (WaitReason, Duration)>,
    ) -> Self {
        let mut tiers: BTreeMap<Tier, Vec<u64>> = BTreeMap::new();
        let mut kinds: BTreeMap<WaitKind, Vec<u64>> = BTreeMap::new();
        for (tier, kind, waited) in waits {
            tiers.entry(tier).or_default().push(waited.as_secs());
            kinds.entry(kind).or_default().push(waited.as_secs());
        }
        let mut reasons: BTreeMap<WaitReason, u64> = BTreeMap::new();
        for (reason, held) in held {
            *reasons.entry(reason).or_default() += held.as_secs();
        }
        Self {
            by_tier: stats(tiers),
            by_kind: stats(kinds),
            held: reasons,
        }
    }

    /// The waits as a table for people to read.
    pub fn render(&self) -> String {
        let mut text = String::new();
        let header = "count  median     p95     max";
        let _ = writeln!(text, "Wait by tier        {header}");
        for (tier, stats) in &self.by_tier {
            let _ = writeln!(text, "  {:<17} {}", name(tier), stats.render());
        }
        let _ = writeln!(text, "Wait by kind        {header}");
        for (kind, stats) in &self.by_kind {
            let _ = writeln!(text, "  {:<17} {}", name(kind), stats.render());
        }
        let _ = writeln!(text, "Time held by reason");
        for (reason, seconds) in &self.held {
            let _ = writeln!(text, "  {:<17} {:>7}", name(reason), duration(*seconds));
        }
        text
    }
}

impl WaitStats {
    pub(super) fn render(&self) -> String {
        format!(
            "{:>5} {:>7} {:>7} {:>7}",
            self.count,
            duration(self.median),
            duration(self.p95),
            duration(self.max)
        )
    }
}

impl Report {
    /// The report as text for people to read.
    pub fn render(&self) -> String {
        let mut text = self.waits.render();
        let hours = self.seconds as f64 / 3600.0;
        let per_hour = |count: usize| match hours > 0.0 {
            true => count as f64 / hours,
            false => 0.0,
        };
        let idle = self.idle_memory as f64 / f64::from(1u32 << 30) / 3600.0;
        let _ = writeln!(text, "Replayed            {}", duration(self.seconds));
        let _ = writeln!(
            text,
            "Runs finished       {} ({:.1} an hour)",
            self.finished,
            per_hour(self.finished)
        );
        let _ = writeln!(text, "Pauses              {}", self.pauses);
        let _ = writeln!(text, "Stops               {}", self.stops);
        text += &self.protection.render();
        let _ = writeln!(text, "Idle memory         {idle:.1} GiB-hours");
        let _ = writeln!(text, "Never started       {}", self.unstarted);
        text
    }
}

/// The stats of each group's waits.
fn stats<K: Ord>(groups: BTreeMap<K, Vec<u64>>) -> BTreeMap<K, WaitStats> {
    (groups.into_iter())
        .map(|(key, waits)| (key, WaitStats::of(waits)))
        .collect()
}

/// The name `value` serializes as, such as `finishing` for a tier.
fn name(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        _ => String::new(),
    }
}

/// `seconds` as hours and minutes, or minutes and seconds below an hour.
pub(super) fn duration(seconds: u64) -> String {
    match seconds {
        0..3600 => format!("{}m{:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h{:02}m", seconds / 3600, seconds % 3600 / 60),
    }
}

/// The name a report gives the runs of `run`.
fn label(run: &RunOf) -> String {
    let key = match &run.key {
        RunKey::CiJob { workflow, name } => format!("{workflow} {name}"),
        RunKey::Command(command) => command.to_string(),
        RunKey::SeedBuild => "seed build".to_owned(),
    };
    format!("{}: {key}", run.repository)
}

/// What a replay counts as it runs.
#[derive(Debug)]
pub(super) struct Tallies {
    start: UnixTime,
    waits: Vec<(Tier, WaitKind, Duration)>,
    held: BTreeMap<WaitReason, Duration>,
    pub(super) finished: usize,
    pub(super) pauses: usize,
    pub(super) stops: usize,
    protection: ProtectionStops,
    /// The estimates protection stopped each piece of work at.
    stopped_at: HashMap<QueueEntryId, Vec<Option<u64>>>,
    idle: u128,
}

impl Tallies {
    pub(super) fn new(start: UnixTime) -> Self {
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
    pub(super) fn protection_stop(&mut self, arrival: &Arrival, estimate: Option<u64>) {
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
    pub(super) fn waited(&mut self, waited: (Tier, WaitKind, Duration)) {
        self.waits.push(waited);
    }

    /// Count `reason` holding back a waiting entry for `step`.
    pub(super) fn held(&mut self, reason: WaitReason, step: Duration) {
        *self.held.entry(reason).or_default() += step;
    }

    /// Count `free` bytes left idle for `step` while work waited for
    /// memory.
    pub(super) fn idle(&mut self, free: u64, step: Duration) {
        self.idle += u128::from(free) * u128::from(step.as_secs());
    }

    /// The report of a replay that ended at `end`, with `unstarted` work.
    pub(super) fn report(self, end: UnixTime, unstarted: usize) -> Report {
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
