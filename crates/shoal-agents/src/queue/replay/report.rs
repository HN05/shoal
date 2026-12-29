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

pub use bookings::{Behind, Bookings, HeldBehind, HeldUp, Slips};
pub use fidelity::{Fidelity, Pair};
pub use scorecard::{Lost, Scorecard};
pub(super) use tallies::{Left, Tallies};
pub use usage::{Series, Shares, Usage};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Report {
    pub waits: Waits,
    pub bookings: Bookings,
    pub seconds: u64,
    pub makespan: Option<u64>,
    pub finished: usize,
    pub pauses: usize,
    pub stops: usize,
    pub oom_kills: usize,
    pub too_large: usize,
    pub lost_seconds: u64,
    pub foreseen_stops: usize,
    pub protection: ProtectionStops,
    pub overruns: Overruns,
    pub past_ram: u128,
    pub idle_memory: u128,
    /// The seconds no build ran although the likely demand of a waiting one
    /// fitted. A scheduler that never starves the machine keeps it at zero.
    pub idled_beside_waits: u64,
    pub unstarted: usize,
    pub unended: usize,
    pub without_curve: usize,
    pub usage: Usage,
    pub waited_with_room: Grouped<Room>,
    /// The capacity a `full` machine wastes. `None` where no step ran.
    pub cores_idle_beside_waits: Option<f64>,
    pub held_beside_idle_cores: BTreeMap<WaitReason, u64>,
    pub completion: Grouped<Stats>,
    pub completion_mean: BTreeMap<WaitKind, u64>,
    /// Its waits and pauses left out, of the runs that ended.
    pub slowdown: Grouped<Ratios>,
    pub command_forecasts: CommandForecasts,
}

/// Runs with different arguments share one history, so many more misses among
/// them would say that it no longer serves them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct CommandForecasts {
    pub with_arguments: Passed,
    pub without_arguments: Passed,
    /// Runs recorded before Shoal kept whether they had arguments.
    pub unknown: Passed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Passed {
    pub runs: usize,
    pub passed: usize,
}

impl CommandForecasts {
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Overruns {
    pub runs: usize,
    pub byte_seconds: u128,
}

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

fn percentile(count: usize, share: f64) -> usize {
    ((count - 1) as f64 * share).round() as usize
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ProtectionStops {
    pub agents: usize,
    pub runs: BTreeMap<String, KeyStops>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct KeyStops {
    pub stops: usize,
    pub repeated: usize,
}

impl ProtectionStops {
    pub fn stops(&self) -> usize {
        self.agents + self.runs.values().map(|key| key.stops).sum::<usize>()
    }

    pub fn repeated(&self) -> usize {
        self.runs.values().map(|key| key.repeated).sum()
    }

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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Waits {
    pub overall: Option<Stats>,
    pub by_tier: BTreeMap<Tier, Stats>,
    pub by_kind: BTreeMap<WaitKind, Stats>,
    pub held: BTreeMap<WaitReason, u64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Stats {
    pub count: usize,
    pub p50: u64,
    pub p90: u64,
    pub max: u64,
}

impl Stats {
    pub(super) fn of(mut figures: Vec<u64>) -> Self {
        figures.sort_unstable();
        let at = |share: f64| figures[percentile(figures.len(), share)];
        Self {
            count: figures.len(),
            p50: at(0.5),
            p90: at(0.9),
            max: figures[figures.len() - 1],
        }
    }
}

impl Waits {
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
        let _ = writeln!(
            text,
            "Idled beside waits  {} without a build although one fitted",
            duration(self.idled_beside_waits)
        );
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

fn gib_hours(byte_seconds: u128) -> f64 {
    byte_seconds as f64 / f64::from(1u32 << 30) / 3600.0
}

fn percent(share: f64) -> String {
    format!("{:.1}%", share * 100.0)
}

fn stats<K: Ord>(groups: BTreeMap<K, Vec<u64>>) -> BTreeMap<K, Stats> {
    (groups.into_iter())
        .map(|(key, waits)| (key, Stats::of(waits)))
        .collect()
}

fn name(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        _ => String::new(),
    }
}

pub(super) fn duration(seconds: u64) -> String {
    match seconds {
        0..3600 => format!("{}m{:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h{:02}m", seconds / 3600, seconds % 3600 / 60),
    }
}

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
