//! What a replay of several machines showed of each placement policy: how
//! long pooled starts and CI jobs waited, how long the jobs ran, and how
//! far behind the seed of the machine each went to was.
use std::{collections::BTreeMap, fmt::Write as _, time::Duration};

use serde::Serialize;

use super::Policy;
use crate::queue::replay::report::{Report, WaitStats, duration};
use crate::queue::waits::WaitKind;

/// The replays of one network under each policy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Comparison {
    pub policies: BTreeMap<Policy, NetworkReport>,
}

/// What a replay of a network showed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct NetworkReport {
    pub starts: PooledStats,
    pub jobs: PooledStats,
    /// By machine name.
    pub machines: BTreeMap<String, MachineReport>,
}

/// What a machine of the network did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MachineReport {
    /// The pooled starts and CI jobs it started.
    pub pooled: usize,
    /// The replay of its own work, beside the pooled work.
    pub own: Report,
}

/// The pooled starts or CI jobs of a replay, in seconds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PooledStats {
    /// From joining the pool until starting on the machine the hub granted.
    pub waits: Option<WaitStats>,
    /// How long a CI job took there, from its start until it ran whole,
    /// stops and runs again included.
    pub runs: Option<WaitStats>,
    /// How far behind that machine's seed was as the hub granted it, of the
    /// work whose machine could tell.
    pub seed_delays: Option<WaitStats>,
    /// Those that never started before the replay ended.
    pub unstarted: usize,
    /// The CI jobs that started but never ran whole before the replay
    /// ended, whose runs count in no run.
    pub unfinished: usize,
}

/// A pooled task that started.
pub(super) struct Started {
    pub(super) kind: WaitKind,
    pub(super) waited: Duration,
    pub(super) seed_delay: Option<Duration>,
    /// How long it took from its start until it ran whole, none where it
    /// never did.
    pub(super) ran: Option<Duration>,
}

impl NetworkReport {
    /// The report of the pooled tasks that `started` and of the kinds of
    /// those `unstarted`, with each machine's report.
    pub(super) fn of(
        started: &[Started],
        unstarted: &[WaitKind],
        machines: BTreeMap<String, MachineReport>,
    ) -> Self {
        let jobs = |kind: WaitKind| kind == WaitKind::Job;
        Self {
            starts: PooledStats::of(started, unstarted, |kind| !jobs(kind)),
            jobs: PooledStats::of(started, unstarted, jobs),
            machines,
        }
    }
}

impl PooledStats {
    /// The stats of the tasks of `started` and `unstarted` whose kind
    /// `counts`.
    fn of(started: &[Started], unstarted: &[WaitKind], counts: impl Fn(WaitKind) -> bool) -> Self {
        let started: Vec<&Started> = started.iter().filter(|task| counts(task.kind)).collect();
        let jobs = |kind: WaitKind| kind == WaitKind::Job;
        let stats = |seconds: Vec<Duration>| {
            let seconds: Vec<u64> = seconds.iter().map(Duration::as_secs).collect();
            (!seconds.is_empty()).then(|| WaitStats::of(seconds))
        };
        Self {
            waits: stats(started.iter().map(|task| task.waited).collect()),
            runs: stats(
                started
                    .iter()
                    .filter(|task| jobs(task.kind))
                    .filter_map(|task| task.ran)
                    .collect(),
            ),
            seed_delays: stats(started.iter().filter_map(|task| task.seed_delay).collect()),
            unstarted: unstarted.iter().filter(|kind| counts(**kind)).count(),
            unfinished: (started.iter())
                .filter(|task| jobs(task.kind) && task.ran.is_none())
                .count(),
        }
    }

    /// Its lines as rows of a table with a column per replay, under
    /// `name`.
    fn rows(name: &str, each: &[&Self]) -> Vec<(String, Vec<String>)> {
        let count = |stats: &Self| stats.waits.map_or(0, |waits| waits.count);
        let column = |stat: fn(&Self) -> Option<WaitStats>| {
            (each.iter())
                .map(|stats| stat(stats).map_or_else(|| "-".to_owned(), summary))
                .collect()
        };
        vec![
            (
                name.to_owned(),
                each.iter().map(|s| count(s).to_string()).collect(),
            ),
            ("  wait".to_owned(), column(|stats| stats.waits)),
            ("  run".to_owned(), column(|stats| stats.runs)),
            ("  seed delay".to_owned(), column(|stats| stats.seed_delays)),
            (
                "  never started".to_owned(),
                each.iter()
                    .map(|stats| stats.unstarted.to_string())
                    .collect(),
            ),
            (
                "  never finished".to_owned(),
                each.iter()
                    .map(|stats| stats.unfinished.to_string())
                    .collect(),
            ),
        ]
    }
}

impl Comparison {
    /// The replays side by side, for people to read.
    pub fn render(&self) -> String {
        let reports: Vec<&NetworkReport> = self.policies.values().collect();
        let mut rows = vec![(
            String::new(),
            self.policies
                .keys()
                .map(|policy| title(*policy).to_owned())
                .collect(),
        )];
        let starts: Vec<&PooledStats> = reports.iter().map(|report| &report.starts).collect();
        rows.extend(PooledStats::rows("Pooled starts", &starts));
        let jobs: Vec<&PooledStats> = reports.iter().map(|report| &report.jobs).collect();
        rows.extend(PooledStats::rows("Pooled CI jobs", &jobs));
        let names = (reports.first()).map_or(Vec::new(), |report| report.machines.keys().collect());
        for name in names {
            let started = (reports.iter())
                .map(|report| {
                    report
                        .machines
                        .get(name)
                        .map_or(0, |machine| machine.pooled)
                })
                .map(|pooled| pooled.to_string())
                .collect();
            rows.push((format!("Started on {name}"), started));
        }
        let mut text = table(&rows);
        text += "(median / p95 / max)\n";
        for (policy, report) in &self.policies {
            for (name, machine) in &report.machines {
                let _ = write!(
                    text,
                    "\n{name}'s own work, {}\n{}",
                    title(*policy),
                    machine.own.render()
                );
            }
        }
        text
    }
}

/// What a report calls `policy`.
fn title(policy: Policy) -> &'static str {
    match policy {
        Policy::Balanced => "balanced",
        Policy::WithoutSeedDelay => "without seed delay",
    }
}

/// `stats` as its median, 95th percentile and maximum.
fn summary(stats: WaitStats) -> String {
    let [median, p95, max] = [stats.median, stats.p95, stats.max].map(duration);
    format!("{median} / {p95} / {max}")
}

/// `rows` as a table whose columns line up.
fn table(rows: &[(String, Vec<String>)]) -> String {
    let first = rows.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    let columns = rows.iter().map(|(_, cells)| cells.len()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|at| {
            (rows.iter())
                .filter_map(|(_, cells)| cells.get(at))
                .map(String::len)
                .max()
        })
        .map(Option::unwrap_or_default)
        .collect();
    let mut text = String::new();
    for (name, cells) in rows {
        let _ = write!(text, "{name:<first$}");
        for (cell, width) in cells.iter().zip(&widths) {
            let _ = write!(text, "  {cell:>width$}");
        }
        text = text.trim_end().to_owned() + "\n";
    }
    text
}
