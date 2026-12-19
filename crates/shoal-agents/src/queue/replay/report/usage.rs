use std::{collections::BTreeMap, time::Duration};

use serde::Serialize;

use super::Grouped;
use crate::queue::waits::WaitKind;

/// How long each point of a [`Series`] covers.
const INTERVAL: Duration = Duration::from_secs(60);

/// What the work used of the cores and memory over a replay.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Usage {
    /// On average over the replay.
    pub mean: Grouped<Shares>,
    pub series: Series,
}

/// The shares of the cores and of the memory the work may use that work
/// used. Memory counts growth outside Shoal's work overall, and can pass
/// the whole.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Shares {
    /// None on a machine without a CPU.
    pub cpu: Option<f64>,
    pub memory: f64,
}

/// The mean shares in each interval from the first arrival.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Series {
    pub interval_seconds: u64,
    pub overall: Vec<Shares>,
    pub by_kind: BTreeMap<WaitKind, Vec<Shares>>,
}

/// The share-seconds of the cores and memory that work used.
#[derive(Debug, Clone, Copy, Default)]
struct Used {
    cpu: f64,
    memory: f64,
    seconds: f64,
}

impl Used {
    fn add(&mut self, shares: Shares, seconds: f64) {
        self.cpu += shares.cpu.unwrap_or(0.0) * seconds;
        self.memory += shares.memory * seconds;
    }

    /// The mean shares over `seconds`, the CPU's where `reads_cpu`.
    fn mean(self, seconds: f64, reads_cpu: bool) -> Shares {
        let mean = |share_seconds: f64| match seconds > 0.0 {
            true => (share_seconds / seconds * 1000.0).round() / 1000.0,
            false => 0.0,
        };
        Shares {
            cpu: reads_cpu.then(|| mean(self.cpu)),
            memory: mean(self.memory),
        }
    }
}

/// The work's use of one interval, or of the whole replay.
#[derive(Debug, Clone, Default)]
struct Span {
    overall: Used,
    by_kind: BTreeMap<WaitKind, Used>,
}

impl Span {
    fn add(&mut self, seconds: f64, overall: Shares, by_kind: &BTreeMap<WaitKind, Shares>) {
        self.overall.add(overall, seconds);
        self.overall.seconds += seconds;
        for (kind, shares) in by_kind {
            self.by_kind.entry(*kind).or_default().add(*shares, seconds);
        }
    }
}

/// What the work used, as a replay counts it.
#[derive(Debug)]
pub(super) struct UsageTally {
    reads_cpu: bool,
    whole: Span,
    intervals: Vec<Span>,
}

impl UsageTally {
    pub(super) fn new(reads_cpu: bool) -> Self {
        Self {
            reads_cpu,
            whole: Span::default(),
            intervals: Vec::new(),
        }
    }

    /// Count `step`, `elapsed` from the start, in which the work used
    /// `overall`, and each kind its share.
    pub(super) fn count(
        &mut self,
        elapsed: Duration,
        step: Duration,
        overall: Shares,
        by_kind: BTreeMap<WaitKind, Shares>,
    ) {
        let seconds = step.as_secs_f64();
        self.whole.add(seconds, overall, &by_kind);
        let index = (elapsed.as_secs() / INTERVAL.as_secs()) as usize;
        if self.intervals.len() <= index {
            self.intervals.resize(index + 1, Span::default());
        }
        self.intervals[index].add(seconds, overall, &by_kind);
    }

    pub(super) fn usage(self) -> Usage {
        let reads_cpu = self.reads_cpu;
        let mean = |span: &Span| {
            let seconds = span.overall.seconds;
            let by_kind = (span.by_kind.iter())
                .map(|(kind, used)| (*kind, used.mean(seconds, reads_cpu)))
                .collect();
            (span.overall.mean(seconds, reads_cpu), by_kind)
        };
        let (overall, by_kind) = mean(&self.whole);
        let kinds: Vec<WaitKind> = self.whole.by_kind.keys().copied().collect();
        let means: Vec<(Shares, BTreeMap<WaitKind, Shares>)> =
            self.intervals.iter().map(mean).collect();
        let by_kind_series = (kinds.into_iter())
            .map(|kind| {
                let shares = (means.iter())
                    .map(|(_, by_kind)| {
                        by_kind.get(&kind).copied().unwrap_or(Shares {
                            cpu: reads_cpu.then_some(0.0),
                            memory: 0.0,
                        })
                    })
                    .collect();
                (kind, shares)
            })
            .collect();
        Usage {
            mean: Grouped {
                overall: (self.whole.overall.seconds > 0.0).then_some(overall),
                by_kind,
            },
            series: Series {
                interval_seconds: INTERVAL.as_secs(),
                overall: means.into_iter().map(|(overall, _)| overall).collect(),
                by_kind: by_kind_series,
            },
        }
    }
}
