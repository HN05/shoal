//! How far a replay strays from what the machine recorded: how long each
//! kind of work waited, and what the work used of the cores and memory
//! over time, measured as the replay measures its own.
use std::{collections::BTreeMap, fmt::Write as _, time::Duration};

use serde::Serialize;

use super::usage::UsageTally;
use super::{Report, Shares, Stats, Usage, name, stats};
use crate::queue::replay::{Arrival, Recording, STEP};
use crate::queue::waits::WaitKind;

/// How a replay compares with what its machine recorded.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Fidelity {
    /// The waits of each kind, recorded and replayed.
    pub waits: BTreeMap<WaitKind, Pair<Stats>>,
    /// The mean shares of the cores and memory the work used.
    pub usage: Pair<Shares>,
    /// The mean over the hours both cover of each hour's difference
    /// between the recorded and replayed mean shares, however it leans.
    pub hourly_error: Option<Shares>,
}

/// A figure as the machine recorded it and as the replay gives it, each
/// none without work to show it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Pair<T> {
    pub recorded: Option<T>,
    pub replayed: Option<T>,
}

impl Fidelity {
    /// How `replayed` compares with what the machine recorded of the work
    /// of `recording`.
    pub fn of(recording: &Recording, replayed: &Report) -> Self {
        let waits = recorded_waits(recording);
        let usage = recorded_usage(recording);
        let kinds = (waits.keys()).chain(replayed.waits.by_kind.keys());
        let waits = kinds
            .map(|kind| {
                let pair = Pair {
                    recorded: waits.get(kind).copied(),
                    replayed: replayed.waits.by_kind.get(kind).copied(),
                };
                (*kind, pair)
            })
            .collect();
        Self {
            waits,
            usage: Pair {
                recorded: usage.mean.overall,
                replayed: replayed.usage.mean.overall,
            },
            hourly_error: hourly_error(&usage.series.overall, &replayed.usage.series.overall),
        }
    }

    /// The comparison as lines for people to read.
    pub fn render(&self) -> String {
        let mut text = String::from("Wait by kind        recorded p50/p90    replayed p50/p90\n");
        let stats = |stats: Option<Stats>| {
            stats.map_or_else(
                || "-".to_owned(),
                |stats| {
                    format!(
                        "{}/{}",
                        super::duration(stats.p50),
                        super::duration(stats.p90)
                    )
                },
            )
        };
        for (kind, pair) in &self.waits {
            let (recorded, replayed) = (stats(pair.recorded), stats(pair.replayed));
            let _ = writeln!(
                text,
                "  {:<17} {recorded:>16}    {replayed:>16}",
                name(kind)
            );
        }
        let shares = |shares: Option<Shares>| {
            shares.map_or_else(
                || "-".to_owned(),
                |shares| format!("{:.0}%/{:.0}%", shares.cpu * 100.0, shares.memory * 100.0),
            )
        };
        let (recorded, replayed) = (shares(self.usage.recorded), shares(self.usage.replayed));
        let _ = writeln!(text, "CPU/memory used     {recorded:>16}    {replayed:>16}");
        if let Some(error) = self.hourly_error {
            let _ = writeln!(
                text,
                "Hourly difference   {:.0}% of the cores, {:.0}% of the memory",
                error.cpu * 100.0,
                error.memory * 100.0
            );
        }
        text
    }
}

/// How long each kind of the work of `recording` waited on the machine
/// that recorded it, from its arrival until its recorded start, as a
/// replay counts the first start of each.
fn recorded_waits(recording: &Recording) -> BTreeMap<WaitKind, Stats> {
    let mut kinds: BTreeMap<WaitKind, Vec<u64>> = BTreeMap::new();
    for arrival in &recording.arrivals {
        let waited = arrival.started_at.duration_since(arrival.at);
        kinds
            .entry(arrival.kind)
            .or_default()
            .push(waited.as_secs());
    }
    stats(kinds)
}

/// What the work of `recording` used of the cores and memory as it ran
/// on the machine that recorded it, from its first arrival: each piece
/// from its recorded start for its recorded duration, as its curve says,
/// or until the last of them ends. Memory overall counts how far memory
/// outside Shoal grew, as a replay counts it.
fn recorded_usage(recording: &Recording) -> Usage {
    let arrivals = &recording.arrivals;
    let Some(start) = arrivals.iter().map(|arrival| arrival.at).min() else {
        return Usage::default();
    };
    let ends = arrivals.iter().filter_map(recorded_end);
    let starts = arrivals.iter().map(|arrival| arrival.started_at);
    let end = ends.chain(starts).max().unwrap_or(start);
    let cores = f64::from(recording.cpu.cores) * 1000.0;
    let memory = recording.memory.work.max(1) as f64;
    let agent = u64::from(recording.cpu.agent_millicores);
    let shares = |(millicores, bytes): (u64, u64)| Shares {
        cpu: millicores as f64 / cores,
        memory: bytes as f64 / memory,
    };
    let mut tally = UsageTally::default();
    let mut now = start;
    while now < end {
        let mut by_kind: BTreeMap<WaitKind, (u64, u64)> = BTreeMap::new();
        for arrival in arrivals {
            let Some(reached) = reached(arrival, now, end) else {
                continue;
            };
            let used = by_kind.entry(arrival.kind).or_default();
            used.0 += arrival.millicores_at(Some(reached), agent);
            used.1 += arrival.memory_at(Some(reached));
        }
        let (millicores, bytes) = (by_kind.values()).fold((0, 0), |(cpu, memory), used| {
            (cpu + used.0, memory + used.1)
        });
        let outside = growth(&recording.outside.growth, now);
        let overall = shares((millicores, bytes.saturating_add(outside)));
        let by_kind = (by_kind.into_iter())
            .map(|(kind, used)| (kind, shares(used)))
            .collect();
        tally.count(now.duration_since(start), STEP, overall, by_kind);
        now = now + STEP;
    }
    tally.usage()
}

/// When `arrival` ended on the machine that recorded it, none where the
/// store holds no end.
fn recorded_end(arrival: &Arrival) -> Option<shoal_protocol::time::UnixTime> {
    Some(arrival.started_at + arrival.runs_for?)
}

/// How far into its recorded run `arrival` was at `now`, none where it had
/// not started or had ended; work without a recorded end runs until `end`.
fn reached(
    arrival: &Arrival,
    now: shoal_protocol::time::UnixTime,
    end: shoal_protocol::time::UnixTime,
) -> Option<Duration> {
    let ended = recorded_end(arrival).unwrap_or(end);
    (arrival.started_at <= now && now < ended).then(|| now.duration_since(arrival.started_at))
}

/// How far memory outside Shoal grew by `now`, as `growth` records it.
fn growth(
    growth: &[(shoal_protocol::time::UnixTime, u64)],
    now: shoal_protocol::time::UnixTime,
) -> u64 {
    (growth.iter().rev())
        .find(|(at, _)| *at <= now)
        .map_or(0, |(_, grown)| *grown)
}

/// The mean over the hours both `recorded` and `replayed` cover of each
/// hour's absolute difference between their mean shares, from minutes.
fn hourly_error(recorded: &[Shares], replayed: &[Shares]) -> Option<Shares> {
    let hours = |minutes: &[Shares]| -> Vec<Shares> {
        (minutes.chunks(60))
            .map(|hour| {
                let count = hour.len() as f64;
                Shares {
                    cpu: hour.iter().map(|shares| shares.cpu).sum::<f64>() / count,
                    memory: hour.iter().map(|shares| shares.memory).sum::<f64>() / count,
                }
            })
            .collect()
    };
    let (recorded, replayed) = (hours(recorded), hours(replayed));
    let count = recorded.len().min(replayed.len());
    if count == 0 {
        return None;
    }
    let differences = recorded.iter().zip(&replayed);
    let (cpu, memory) = differences.fold((0.0, 0.0), |(cpu, memory), (recorded, replayed)| {
        (
            cpu + (recorded.cpu - replayed.cpu).abs(),
            memory + (recorded.memory - replayed.memory).abs(),
        )
    });
    Some(Shares {
        cpu: cpu / count as f64,
        memory: memory / count as f64,
    })
}

#[cfg(test)]
mod tests;
