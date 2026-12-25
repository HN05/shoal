use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::pressure::{Measured, Percent, PressureReading};
use shoal_schedule::{
    overlap::{Overlap, Seen},
    overrun::Margin,
};
use shoal_store::{Key, Write};
use tokio::time::Instant;

use crate::process::load::{MemoryPressure, MemoryReading, WorkMemory};
use crate::time::UnixTime;

const RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);

shoal_store::stored_record! {
    pub(crate) OverrunKind(OverrunRecord) kind memory_overruns {
        fn key(overrun: &OverrunRecord) -> Key {
            overrun_key(overrun)
        }
    }
    schema = crate::SCHEMA;
    writer = OverrunWriter;
    samples = vec![
        OverrunRecord {
            began: UnixTime::from_seconds(1_797_000_000),
            seconds: 95,
            peak_over: 3 << 30,
            margin_bytes: 4 << 30,
            margin_seconds: 120,
            swap_filled: 1 << 30,
            peak_stall: Some(Percent::try_from(2.5).expect("finite")),
            ride: RideEnd::Recovered,
            overlap: None,
            pace: None,
        },
        OverrunRecord {
            began: UnixTime::from_seconds(1_797_000_600),
            seconds: 10,
            peak_over: 5 << 30,
            margin_bytes: 0,
            margin_seconds: 0,
            swap_filled: 0,
            peak_stall: None,
            ride: RideEnd::NoMargin,
            overlap: None,
            pace: None,
        },
        OverrunRecord {
            began: UnixTime::from_seconds(1_797_001_200),
            seconds: 30,
            peak_over: 2 << 30,
            margin_bytes: 4 << 30,
            margin_seconds: 120,
            swap_filled: 0,
            peak_stall: None,
            ride: RideEnd::Unpredicted,
            overlap: None,
            pace: None,
        },
        OverrunRecord {
            began: UnixTime::from_seconds(1_797_001_800),
            seconds: 20,
            peak_over: 2 << 30,
            margin_bytes: 4 << 30,
            margin_seconds: 120,
            swap_filled: 1 << 30,
            peak_stall: None,
            ride: RideEnd::Stall,
            overlap: None,
            pace: None,
        },
        OverrunRecord {
            began: UnixTime::from_seconds(1_797_002_400),
            seconds: 60,
            peak_over: 4 << 30,
            margin_bytes: 4 << 30,
            margin_seconds: 120,
            swap_filled: 4 << 30,
            peak_stall: None,
            ride: RideEnd::Swap,
            overlap: None,
            pace: None,
        },
        OverrunRecord {
            began: UnixTime::from_seconds(1_797_003_000),
            seconds: 150,
            peak_over: 1 << 30,
            margin_bytes: 4 << 30,
            margin_seconds: 120,
            swap_filled: 0,
            peak_stall: None,
            ride: RideEnd::Time,
            overlap: None,
            pace: None,
        },
        OverrunRecord {
            began: UnixTime::from_seconds(1_797_003_600),
            seconds: 150,
            peak_over: 1 << 30,
            margin_bytes: 4 << 30,
            margin_seconds: 120,
            swap_filled: 1 << 30,
            peak_stall: None,
            ride: RideEnd::Recovered,
            overlap: Some(OverlapSeen::Helped),
            pace: Some(Percent::try_from(70.5).expect("finite")),
        },
        OverrunRecord {
            began: UnixTime::from_seconds(1_797_004_200),
            seconds: 150,
            peak_over: 1 << 30,
            margin_bytes: 4 << 30,
            margin_seconds: 120,
            swap_filled: 1 << 30,
            peak_stall: None,
            ride: RideEnd::Time,
            overlap: Some(OverlapSeen::Hurt),
            pace: Some(Percent::try_from(20.5).expect("finite")),
        },
    ];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OverrunRecord {
    pub began: UnixTime,
    pub seconds: u64,
    pub peak_over: u64,
    pub margin_bytes: u64,
    pub margin_seconds: u64,
    pub swap_filled: u64,
    pub peak_stall: Option<Percent>,
    pub ride: RideEnd,
    #[serde(default)]
    pub overlap: Option<OverlapSeen>,
    #[serde(default)]
    pub pace: Option<Percent>,
}

shoal_states::states! {
    OverlapSeen {
        Helped => "helped",
        Hurt => "hurt",
    }
}

shoal_states::states! {
    RideEnd {
        Recovered => "recovered",
        NoMargin => "no_margin",
        Unpredicted => "unpredicted",
        Stall => "stall",
        Swap => "swap",
        Time => "time",
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Sample {
    pub(crate) past_stop: bool,
    /// What the work holds past its limit goes to swap, not RAM, so it rides out
    /// the margin's bytes without a predicted end or the margin's time, while stall
    /// stays below its stop level and swap keeps room for the slice and the machine.
    pub(crate) throttled: bool,
    pub(crate) keeps_free: u64,
    pub(crate) stalled: bool,
    pub(crate) over: u64,
    pub(crate) stall: Option<f64>,
    pub(crate) swap_used: Option<u64>,
    pub(crate) overlap: Option<Seen>,
}

impl Sample {
    /// `pressure` is the reading's without the stall judged harmless, which
    /// the overrun's record still shows.
    pub(super) fn of(
        reading: &MemoryReading,
        pressure: MemoryPressure,
        warning_percent: u8,
        stop_percent: u8,
    ) -> Self {
        let (work, throttles) = match reading.work {
            Some(WorkMemory::Read {
                memory,
                stall,
                throttled,
                ..
            }) => (Some((memory, stall)), throttled),
            _ => (None, false),
        };
        let work_alone = matches!(
            pressure.critical,
            Some(PressureReading::InUse {
                of: Measured::Work,
                ..
            })
        );
        let throttled = throttles && work_alone;
        let kept_of = match work {
            Some((memory, _)) if throttled => memory.total,
            _ => reading.memory.total,
        };
        let readings = std::iter::once((reading.memory, reading.stall)).chain(work);
        let (over, stall) = readings.fold((0u64, None), |(over, stall), (memory, read)| {
            let past = memory
                .used()
                .saturating_sub(share(memory.total, warning_percent));
            let full = read.map(|read| read.full_avg10);
            (over.max(past), higher(stall, full))
        });
        Self {
            past_stop: pressure.critical.is_some(),
            throttled,
            keeps_free: share(kept_of, 100u8.saturating_sub(stop_percent)),
            stalled: pressure.stalled.is_some(),
            over,
            stall,
            swap_used: reading.swap.map(|swap| swap.used()),
            overlap: None,
        }
    }

    fn helps(&self) -> bool {
        (self.overlap).is_some_and(|seen| seen.overlap == Overlap::Helps)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Allowance {
    pub(crate) margin: Margin,
    pub(crate) extends_while_it_helps: bool,
}

impl Allowance {
    pub(crate) const NONE: Self = Self {
        margin: Margin::NONE,
        extends_while_it_helps: false,
    };

    fn tightened(self, other: Self) -> Self {
        Self {
            margin: Margin {
                bytes: self.margin.bytes.min(other.margin.bytes),
                lasts: self.margin.lasts.min(other.margin.lasts),
            },
            extends_while_it_helps: self.extends_while_it_helps && other.extends_while_it_helps,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Overrun {
    began: Instant,
    began_at: UnixTime,
    allowance: Allowance,
    counted: Duration,
    latest: Instant,
    answered: Option<OverlapSeen>,
    overlap: Option<OverlapSeen>,
    pace: Option<f64>,
    swap_free: u64,
    swap_at_start: Option<u64>,
    peak_over: u64,
    swap_filled: u64,
    peak_stall: Option<f64>,
    ended: Option<RideEnd>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Followed {
    pub(crate) riding: bool,
    /// None once the ride-out ended, or under stall.
    pub(crate) left: Margin,
    pub(crate) ended: Option<OverrunRecord>,
}

#[derive(Debug, Default)]
pub(crate) struct Overruns {
    current: Option<Overrun>,
}

impl Overruns {
    /// While the overrun rides out, `rides` says whether the running work frees
    /// the bytes it runs past the plan within the margin left.
    pub(crate) fn follow(
        &mut self,
        (now, at): (Instant, UnixTime),
        sample: Option<&Sample>,
        allowance: impl FnOnce() -> (u64, Allowance),
        rides: impl FnOnce(Margin, u64) -> bool,
    ) -> Followed {
        let Some(sample) = sample else {
            return Followed {
                riding: false,
                left: Margin::NONE,
                ended: None,
            };
        };
        if !sample.past_stop {
            let ended = self.current.take().map(|overrun| overrun.record(now));
            return Followed {
                riding: false,
                left: Margin::NONE,
                ended,
            };
        }
        let overrun =
            (self.current).get_or_insert_with(|| Overrun::new((now, at), allowance(), sample));
        overrun.observe(now, sample);
        if overrun.ended.is_none() {
            overrun.ended = overrun.ends(now, sample, rides);
        }
        Followed {
            riding: overrun.ended.is_none(),
            left: overrun.left(sample),
            ended: None,
        }
    }

    /// A reload never widens an allowance the overrun began with.
    pub(super) fn reload(&mut self, allowance: impl FnOnce(u64) -> Allowance) {
        if let Some(overrun) = &mut self.current {
            let reloaded = allowance(overrun.swap_free);
            overrun.allowance = overrun.allowance.tightened(reloaded);
        }
    }
}

impl Overrun {
    fn new(
        (now, at): (Instant, UnixTime),
        (swap_free, allowance): (u64, Allowance),
        sample: &Sample,
    ) -> Self {
        Self {
            began: now,
            began_at: at,
            allowance,
            counted: Duration::ZERO,
            latest: now,
            answered: None,
            overlap: None,
            pace: None,
            swap_free,
            swap_at_start: sample.swap_used,
            peak_over: 0,
            swap_filled: 0,
            peak_stall: None,
            ended: None,
        }
    }

    fn observe(&mut self, now: Instant, sample: &Sample) {
        let since = now.saturating_duration_since(self.latest);
        self.latest = now;
        if !self.extends(sample) {
            self.counted = self.counted.saturating_add(since);
        }
        if let Some(seen) = sample.overlap {
            self.pace = seen.pace.or(self.pace);
            let answer = match seen.overlap {
                Overlap::Helps => Some(OverlapSeen::Helped),
                Overlap::Hurts => Some(OverlapSeen::Hurt),
                Overlap::Unknown(_) => None,
            };
            self.answered = answer.or(self.answered);
            if seen.runs > 1 {
                self.overlap = answer.or(self.overlap);
            }
        }
        self.peak_over = self.peak_over.max(sample.over);
        let filled = (sample.swap_used.zip(self.swap_at_start))
            .map_or(0, |(used, start)| used.saturating_sub(start));
        self.swap_filled = self.swap_filled.max(filled);
        self.peak_stall = higher(self.peak_stall, sample.stall);
    }

    /// Stall passing its stop level ends the ride-out whatever margin is left.
    fn ends(
        &self,
        now: Instant,
        sample: &Sample,
        rides: impl FnOnce(Margin, u64) -> bool,
    ) -> Option<RideEnd> {
        let left = self.left(sample);
        if self.allowance.margin.is_none() {
            return Some(RideEnd::NoMargin);
        }
        if sample.stalled {
            return Some(RideEnd::Stall);
        }
        if left.bytes == 0 {
            return Some(RideEnd::Swap);
        }
        if sample.throttled {
            return self.swap_short(sample).then_some(RideEnd::Swap);
        }
        let extends = self.extends(sample);
        if !extends && left.lasts.is_zero() {
            return Some(RideEnd::Time);
        }
        if extends || self.helped_last() {
            let overdue = now.saturating_duration_since(self.began) >= self.allowance.margin.lasts;
            return (overdue && self.swap_short(sample)).then_some(RideEnd::Swap);
        }
        (!rides(left, sample.over)).then_some(RideEnd::Unpredicted)
    }

    fn extends(&self, sample: &Sample) -> bool {
        self.allowance.extends_while_it_helps && sample.helps()
    }

    /// The work then needs no predicted end while the margin's time lasts.
    fn helped_last(&self) -> bool {
        self.allowance.extends_while_it_helps && self.answered == Some(OverlapSeen::Helped)
    }

    fn swap_short(&self, sample: &Sample) -> bool {
        self.swap_free.saturating_sub(self.swap_filled) <= sample.keeps_free
    }

    fn left(&self, sample: &Sample) -> Margin {
        let spent = matches!(
            self.ended,
            Some(RideEnd::NoMargin | RideEnd::Stall | RideEnd::Swap | RideEnd::Time)
        );
        if spent || sample.stalled {
            return Margin::NONE;
        }
        let margin = self.allowance.margin;
        Margin {
            bytes: margin.bytes.saturating_sub(self.swap_filled),
            lasts: margin.lasts.saturating_sub(self.counted),
        }
    }

    fn record(self, now: Instant) -> OverrunRecord {
        OverrunRecord {
            began: self.began_at,
            seconds: now.saturating_duration_since(self.began).as_secs(),
            peak_over: self.peak_over,
            margin_bytes: self.allowance.margin.bytes,
            margin_seconds: self.allowance.margin.lasts.as_secs(),
            swap_filled: self.swap_filled,
            peak_stall: (self.peak_stall).and_then(|stall| Percent::try_from(stall).ok()),
            ride: self.ended.unwrap_or(RideEnd::Recovered),
            overlap: self.overlap,
            pace: (self.pace).and_then(|pace| Percent::try_from(pace * 100.0).ok()),
        }
    }
}

pub(crate) fn allowance(machine: &crate::config::machine::Machine, swap_free: u64) -> Allowance {
    let margin = machine.overrun_margin(swap_free);
    Allowance {
        margin: Margin {
            bytes: margin.bytes,
            lasts: margin.lasts,
        },
        extends_while_it_helps: margin.extends_while_it_helps,
    }
}

fn share(bytes: u64, percent: u8) -> u64 {
    let share = u128::from(bytes) * u128::from(percent) / 100;
    u64::try_from(share).unwrap_or(u64::MAX)
}

fn higher(one: Option<f64>, other: Option<f64>) -> Option<f64> {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.max(other)),
        (one, other) => one.or(other),
    }
}

pub(crate) fn record(tx: &Write<'_>, overrun: &OverrunRecord, now: UnixTime) {
    let writer = OverrunWriter::new();
    let expired: Vec<Key> = (tx.state().all::<OverrunKind>())
        .filter(|kept| now.duration_since(kept.began) >= RETENTION)
        .map(overrun_key)
        .collect();
    for key in &expired {
        tx.remove(&writer, key);
    }
    tx.put(&writer, overrun.clone());
}

fn overrun_key(overrun: &OverrunRecord) -> Key {
    Key::new(overrun.began.seconds().to_string())
}

#[cfg(test)]
mod tests;
