use std::{collections::BTreeMap, time::Duration};

use serde::Serialize;

use super::Grouped;
use crate::queue::waits::WaitKind;

const INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Usage {
    pub mean: Grouped<Shares>,
    pub series: Series,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Shares {
    pub cpu: f64,
    pub memory: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Series {
    pub interval_seconds: u64,
    pub overall: Vec<Shares>,
    pub by_kind: BTreeMap<WaitKind, Vec<Shares>>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Used {
    cpu: f64,
    memory: f64,
    seconds: f64,
}

impl Used {
    fn add(&mut self, shares: Shares, seconds: f64) {
        self.cpu += shares.cpu * seconds;
        self.memory += shares.memory * seconds;
    }

    fn mean(self, seconds: f64) -> Shares {
        let mean = |share_seconds: f64| match seconds > 0.0 {
            true => (share_seconds / seconds * 1000.0).round() / 1000.0,
            false => 0.0,
        };
        Shares {
            cpu: mean(self.cpu),
            memory: mean(self.memory),
        }
    }
}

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

#[derive(Debug, Default)]
pub(super) struct UsageTally {
    whole: Span,
    intervals: Vec<Span>,
}

impl UsageTally {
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
        let mean = |span: &Span| {
            let seconds = span.overall.seconds;
            let by_kind = (span.by_kind.iter())
                .map(|(kind, used)| (*kind, used.mean(seconds)))
                .collect();
            (span.overall.mean(seconds), by_kind)
        };
        let (overall, by_kind) = mean(&self.whole);
        let kinds: Vec<WaitKind> = self.whole.by_kind.keys().copied().collect();
        let means: Vec<(Shares, BTreeMap<WaitKind, Shares>)> =
            self.intervals.iter().map(mean).collect();
        let by_kind_series = (kinds.into_iter())
            .map(|kind| {
                let shares = (means.iter())
                    .map(|(_, by_kind)| by_kind.get(&kind).copied().unwrap_or_default())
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
