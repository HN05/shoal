//! What a replay, or the recorded waits, show of a policy: how long work
//! waited by tier and kind and for what, how much ran and how long it took,
//! what the work used of the cores and memory, and what sat free while work
//! waited.
use std::{collections::BTreeMap, fmt::Write as _, iter::Sum, time::Duration};

use serde::Serialize;
use shoal_daemon_base::run_usage::RunKey;
use shoal_protocol::rank::Tier;

use super::RunOf;
use crate::queue::waits::{Started, WaitKind, WaitReason};

mod bookings;
mod fidelity;
mod scorecard;
mod tallies;
mod usage;

pub use bookings::{Behind, Bookings, HeldBehind};
pub use fidelity::{Fidelity, Pair};
pub use scorecard::{Lost, Scorecard};
pub(super) use tallies::{Left, Tallies};
pub use usage::{Series, Shares, Usage};

/// What a replay of recorded work showed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Report {
    pub waits: Waits,
    pub bookings: Bookings,
    /// The seconds from the first arrival to the replay's end.
    pub seconds: u64,
    /// The seconds from the first arrival to the last end of work, none
    /// where no work ended.
    pub makespan: Option<u64>,
    /// The runs that ended.
    pub finished: usize,
    /// The pauses higher-ranked work made commands take.
    pub pauses: usize,
    /// The commands stopped, by higher-ranked work or a pause that lasted
    /// too long, which ran again from their start.
    pub stops: usize,
    /// The runs the kernel's OOM killer killed, which ran again from their
    /// start.
    pub oom_kills: usize,
    /// The builds that failed as larger than the machine.
    pub too_large: usize,
    /// The seconds stopped and killed runs had run, which they ran again.
    pub lost_seconds: u64,
    /// The stops and kills of runs that started although the estimates of
    /// the running work, without margins, passed the machine's memory.
    pub foreseen_stops: usize,
    pub protection: ProtectionStops,
    pub overruns: Overruns,
    /// The byte-seconds the running work and growth outside it held past
    /// RAM, which the kernel swapped while they ran.
    pub past_ram: u128,
    /// The byte-seconds of memory left free while work waited for memory.
    pub idle_memory: u128,
    /// The work that never started before the replay ended.
    pub unstarted: usize,
    /// The CI jobs, commands and seed builds that started and did not end
    /// before the replay did.
    pub unended: usize,
    /// The CI jobs, commands and seed builds whose curves read no CPU,
    /// which run for their recorded durations and load no core.
    pub without_curve: usize,
    pub usage: Usage,
    /// The seconds waiting work spent while idle cores or free memory had
    /// room for it.
    pub waited_with_room: Grouped<Room>,
    /// The share of the cores' time left idle while waiting work could have
    /// used it: the capacity a `full` machine wastes. None where no step
    /// ran.
    pub cores_idle_beside_waits: Option<f64>,
    /// The seconds each reason held waiting work while idle cores had room
    /// for it: what keeps the cores idle while work waits.
    pub held_beside_idle_cores: BTreeMap<WaitReason, u64>,
    /// The seconds from each piece of work's arrival to its end, of the
    /// work that ended.
    pub completion: Grouped<Stats>,
    /// Their mean by kind.
    pub completion_mean: BTreeMap<WaitKind, u64>,
    /// How many times its recorded duration each run with a curve took to
    /// run, its waits and pauses left out, of the runs that ended.
    pub slowdown: Grouped<Ratios>,
    /// How often the runs of configured commands passed their forecasts.
    pub command_forecasts: CommandForecasts,
}

/// How often the runs of configured commands passed the high memory
/// forecast before them, by whether arguments followed the command. Runs
/// with different arguments share one history, so many more misses among
/// them would say that it no longer serves them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct CommandForecasts {
    pub with_arguments: Passed,
    pub without_arguments: Passed,
    /// Runs recorded before Shoal kept whether they had arguments.
    pub unknown: Passed,
}

/// The runs that passed their forecast at any time, of those that had one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Passed {
    pub runs: usize,
    pub passed: usize,
}

impl CommandForecasts {
    /// Count a run with or without `arguments` that `passed` its forecast
    /// or stayed within it.
    pub(super) fn count(&mut self, arguments: Option<bool>, passed: bool) {
        let group = match arguments {
            Some(true) => &mut self.with_arguments,
            Some(false) => &mut self.without_arguments,
            None => &mut self.unknown,
        };
        group.runs += 1;
        group.passed += usize::from(passed);
    }

    fn render(&self) -> String {
        let groups = [
            ("with arguments", self.with_arguments),
            ("without", self.without_arguments),
            ("unknown", self.unknown),
        ];
        let mut text = String::new();
        for (name, group) in groups.into_iter().filter(|(_, group)| group.runs > 0) {
            let _ = writeln!(text, "  {name:<17} {} of {} runs", group.passed, group.runs);
        }
        match text.is_empty() {
            true => text,
            false => format!("Configured commands past their forecast memory\n{text}"),
        }
    }
}

/// The CI jobs, commands and seed builds that held more than admission
/// counted them at as their curves rose past it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Overruns {
    pub runs: usize,
    /// The byte-seconds they held beyond what admission counted them at.
    pub byte_seconds: u128,
}

/// A figure over all work, none without any, and over each kind's.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Grouped<T> {
    pub overall: Option<T>,
    pub by_kind: BTreeMap<WaitKind, T>,
}

impl<T> Default for Grouped<T> {
    fn default() -> Self {
        Self {
            overall: None,
            by_kind: BTreeMap::new(),
        }
    }
}

impl<T> Grouped<T> {
    /// `summary` of all `values`, and of each kind's.
    fn of<V: Clone>(values: Vec<(WaitKind, V)>, summary: fn(Vec<V>) -> T) -> Self {
        let overall = (!values.is_empty())
            .then(|| summary(values.iter().map(|(_, value)| value.clone()).collect()));
        let mut kinds: BTreeMap<WaitKind, Vec<V>> = BTreeMap::new();
        for (kind, value) in values {
            kinds.entry(kind).or_default().push(value);
        }
        Self {
            overall,
            by_kind: (kinds.into_iter())
                .map(|(kind, values)| (kind, summary(values)))
                .collect(),
        }
    }

    /// Its rows under `title`, each `row` of a figure, with `header`'s
    /// columns.
    fn render(&self, title: &str, header: &str, row: impl Fn(&T) -> String) -> String {
        let Some(overall) = &self.overall else {
            return String::new();
        };
        let mut text = format!("{title:<19} {header}\n");
        let _ = writeln!(text, "  {:<17} {}", "all", row(overall));
        for (kind, value) in &self.by_kind {
            let _ = writeln!(text, "  {:<17} {}", name(kind), row(value));
        }
        text
    }
}

/// The seconds work waited while the machine had room for it: idle cores
/// for the CPU it uses, and free memory for its estimate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Room {
    pub cpu: u64,
    pub memory: u64,
}

impl Sum for Room {
    fn sum<I: Iterator<Item = Self>>(rooms: I) -> Self {
        rooms.fold(Self::default(), |sum, room| Self {
            cpu: sum.cpu + room.cpu,
            memory: sum.memory + room.memory,
        })
    }
}

/// The ratios of a group of runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Ratios {
    pub count: usize,
    pub min: f64,
    pub mean: f64,
    pub p50: f64,
    pub p90: f64,
    pub max: f64,
}

impl Ratios {
    /// The ratios of `values`, at least one.
    fn of(mut values: Vec<f64>) -> Self {
        values.sort_unstable_by(f64::total_cmp);
        let round = |value: f64| (value * 100.0).round() / 100.0;
        let at = |share: f64| round(values[percentile(values.len(), share)]);
        Self {
            count: values.len(),
            min: at(0.0),
            mean: round(values.iter().sum::<f64>() / values.len() as f64),
            p50: at(0.5),
            p90: at(0.9),
            max: at(1.0),
        }
    }

    fn render(&self) -> String {
        format!(
            "{:>5} {:>7.2} {:>7.2} {:>7.2} {:>7.2} {:>7.2}",
            self.count, self.min, self.mean, self.p50, self.p90, self.max
        )
    }
}

/// The index of the `share` percentile among `count` sorted values.
fn percentile(count: usize, share: f64) -> usize {
    ((count - 1) as f64 * share).round() as usize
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
    /// All work's, none where none started.
    pub overall: Option<Stats>,
    /// By the tier the work had before it waited.
    pub by_tier: BTreeMap<Tier, Stats>,
    pub by_kind: BTreeMap<WaitKind, Stats>,
    /// The seconds waiting work spent held by each reason.
    pub held: BTreeMap<WaitReason, u64>,
}

/// The seconds of a group of entries, such as their waits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Stats {
    pub count: usize,
    pub p50: u64,
    pub p90: u64,
    pub max: u64,
}

impl Stats {
    /// The stats of `seconds`, at least one.
    pub(super) fn of(mut seconds: Vec<u64>) -> Self {
        seconds.sort_unstable();
        let at = |share: f64| seconds[percentile(seconds.len(), share)];
        Self {
            count: seconds.len(),
            p50: at(0.5),
            p90: at(0.9),
            max: seconds[seconds.len() - 1],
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
        let mut all = Vec::new();
        let mut tiers: BTreeMap<Tier, Vec<u64>> = BTreeMap::new();
        let mut kinds: BTreeMap<WaitKind, Vec<u64>> = BTreeMap::new();
        for (tier, kind, waited) in waits {
            all.push(waited.as_secs());
            tiers.entry(tier).or_default().push(waited.as_secs());
            kinds.entry(kind).or_default().push(waited.as_secs());
        }
        let mut reasons: BTreeMap<WaitReason, u64> = BTreeMap::new();
        for (reason, held) in held {
            *reasons.entry(reason).or_default() += held.as_secs();
        }
        Self {
            overall: (!all.is_empty()).then(|| Stats::of(all)),
            by_tier: stats(tiers),
            by_kind: stats(kinds),
            held: reasons,
        }
    }

    /// The waits as a table for people to read.
    pub fn render(&self) -> String {
        let mut text = String::new();
        let _ = writeln!(text, "Wait                {STATS_HEADER}");
        if let Some(overall) = &self.overall {
            let _ = writeln!(text, "  {:<17} {}", "all", overall.render());
        }
        let _ = writeln!(text, "Wait by tier        {STATS_HEADER}");
        for (tier, stats) in &self.by_tier {
            let _ = writeln!(text, "  {:<17} {}", name(tier), stats.render());
        }
        let _ = writeln!(text, "Wait by kind        {STATS_HEADER}");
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

/// The columns [`Stats::render`] fills.
const STATS_HEADER: &str = "count     p50     p90     max";

impl Stats {
    pub(super) fn render(&self) -> String {
        format!(
            "{:>5} {:>7} {:>7} {:>7}",
            self.count,
            duration(self.p50),
            duration(self.p90),
            duration(self.max)
        )
    }
}

impl Report {
    /// The report as text for people to read.
    pub fn render(&self) -> String {
        let mut text = self.waits.render();
        text += &self.bookings.render();
        let hours = self.seconds as f64 / 3600.0;
        let per_hour = |count: usize| match hours > 0.0 {
            true => count as f64 / hours,
            false => 0.0,
        };
        let idle = gib_hours(self.idle_memory);
        let _ = writeln!(text, "Replayed            {}", duration(self.seconds));
        if let Some(makespan) = self.makespan {
            let _ = writeln!(text, "Last end            {}", duration(makespan));
        }
        let _ = writeln!(
            text,
            "Runs finished       {} ({:.1} an hour)",
            self.finished,
            per_hour(self.finished)
        );
        let _ = writeln!(text, "Pauses              {}", self.pauses);
        let _ = writeln!(text, "Stops               {}", self.stops);
        let _ = writeln!(text, "OOM kills           {}", self.oom_kills);
        text += &self.protection.render();
        let overrun = gib_hours(self.overruns.byte_seconds);
        let _ = writeln!(
            text,
            "Overruns            {} runs, {overrun:.1} GiB·h past what admission counted",
            self.overruns.runs
        );
        let _ = writeln!(
            text,
            "Past RAM            {:.1} GiB·h of running work in swap",
            gib_hours(self.past_ram)
        );
        let _ = writeln!(text, "Idle memory         {idle:.1} GiB-hours");
        let _ = writeln!(text, "Never started       {}", self.unstarted);
        let _ = writeln!(text, "Never ended         {}", self.unended);
        if self.without_curve > 0 {
            let _ = writeln!(
                text,
                "Without a CPU curve {} runs, at their recorded durations",
                self.without_curve
            );
        }
        text += &(self.usage.mean).render("Used", "    CPU  memory", |shares| {
            format!("{:>7} {:>7}", percent(shares.cpu), percent(shares.memory))
        });
        text += &(self.waited_with_room).render("Waited with room", "    CPU  memory", |room| {
            format!("{:>7} {:>7}", duration(room.cpu), duration(room.memory))
        });
        text += &(self.completion).render("Arrival to end", STATS_HEADER, Stats::render);
        text += &(self.slowdown).render(
            "Slowdown",
            "count     min    mean     p50     p90     max",
            Ratios::render,
        );
        text += &self.command_forecasts.render();
        text
    }
}

/// `byte_seconds` in GiB-hours.
fn gib_hours(byte_seconds: u128) -> f64 {
    byte_seconds as f64 / f64::from(1u32 << 30) / 3600.0
}

/// `share` as a percentage.
fn percent(share: f64) -> String {
    format!("{:.1}%", share * 100.0)
}

/// The stats of each group's waits.
fn stats<K: Ord>(groups: BTreeMap<K, Vec<u64>>) -> BTreeMap<K, Stats> {
    (groups.into_iter())
        .map(|(key, waits)| (key, Stats::of(waits)))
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
        RunKey::CiJob {
            workflow,
            name,
            labels,
        } => format!("{workflow} {name} on {}", labels.join(", ")),
        RunKey::Command(command) => command.to_string(),
        RunKey::SeedBuild { cache } => format!("warming {cache}"),
    };
    format!("{}: {key}", run.repository)
}

#[cfg(test)]
mod tests;
