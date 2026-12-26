//! Follow each memory overrun past its stop level: ride it out while the
//! machine's margin lasts and the running work is predicted to free enough
//! within it, or only throttled work overruns, and keep a record of it,
//! with how swap and stall responded, so a later change can learn the
//! margin from them. `docs/design/protection.md`
//! gives the rule under Overruns.
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::pressure::{Measured, Percent, PressureReading};
use shoal_schedule::overrun::Margin;
use shoal_store::{Key, Write};
use tokio::time::Instant;

use crate::process::load::{MemoryPressure, MemoryReading, WorkMemory};
use crate::time::UnixTime;

/// How long the store keeps an overrun's record.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

shoal_store::stored_record! {
    /// One overrun of memory in use past its stop level.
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
        },
    ];
}

/// An overrun of memory in use past its stop level, from when a sample
/// first found it until one found memory back below that level.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OverrunRecord {
    pub began: UnixTime,
    /// How long it lasted.
    pub seconds: u64,
    /// The most bytes memory ran past admission's plan.
    pub peak_over: u64,
    /// The margin it began with.
    pub margin_bytes: u64,
    pub margin_seconds: u64,
    /// The most bytes swap filled past what it held as the overrun began.
    pub swap_filled: u64,
    /// The highest full stall over ten seconds, none without a reading.
    pub peak_stall: Option<Percent>,
    pub ride: RideEnd,
}

shoal_states::states! {
    /// How riding an overrun out ended.
    RideEnd {
        /// Memory fell back below its stop level while it rode out.
        Recovered => "recovered",
        /// The machine had no margin, so nothing rode out.
        NoMargin => "no_margin",
        /// The running work was predicted to free too little within the
        /// margin.
        Unpredicted => "unpredicted",
        /// Full stall passed its stop level.
        Stall => "stall",
        /// Swap filled by the margin's amount.
        Swap => "swap",
        /// The margin's time passed.
        Time => "time",
    }
}

/// What one sample tells an overrun.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Sample {
    /// Whether memory in use passed its stop level.
    pub(crate) past_stop: bool,
    /// Where only Shoal's work passed it, and the kernel throttles that
    /// work at its limit, what a ride keeps of swap.
    pub(crate) throttled: Option<Throttled>,
    /// Whether full stall passed its stop level, held or not.
    pub(crate) stalled: bool,
    /// How far, in bytes, memory runs past admission's plan.
    pub(crate) over: u64,
    /// The full stall over ten seconds, in percent.
    pub(crate) stall: Option<f64>,
    /// The bytes of swap in use.
    pub(crate) swap_used: Option<u64>,
}

/// An overrun of work the kernel throttles at its limit. What the work
/// holds past the limit goes to swap, not RAM, so it rides out the margin's
/// bytes without a predicted end or the margin's time, while stall stays
/// below its stop level and swap keeps room for the slice and the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Throttled {
    /// The bytes of swap on disk the ride keeps free: the share of the
    /// limit that the stop level keeps free below it.
    pub(crate) keeps_free: u64,
}

impl Sample {
    /// What `reading` tells an overrun, where admission plans memory up to
    /// `warning_percent` of it in use, and stops work past `stop_percent`.
    /// `pressure` is the reading's without the stall judged harmless, which
    /// the overrun's record still shows.
    pub(super) fn of(
        reading: &MemoryReading,
        pressure: MemoryPressure,
        warning_percent: u8,
        stop_percent: u8,
    ) -> Self {
        let (work, throttled) = match reading.work {
            Some(WorkMemory::Read {
                memory,
                stall,
                throttled,
                ..
            }) => (Some((memory, stall)), throttled.then_some(memory.total)),
            _ => (None, None),
        };
        let work_alone = matches!(
            pressure.critical,
            Some(PressureReading::InUse {
                of: Measured::Work,
                ..
            })
        );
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
            throttled: throttled.filter(|_| work_alone).map(|limit| Throttled {
                keeps_free: share(limit, 100u8.saturating_sub(stop_percent)),
            }),
            stalled: pressure.stalled.is_some(),
            over,
            stall,
            swap_used: reading.swap.map(|swap| swap.used()),
        }
    }
}

/// The overrun underway.
#[derive(Debug, Clone, PartialEq)]
struct Overrun {
    began: Instant,
    began_at: UnixTime,
    margin: Margin,
    /// The swap on disk free as it began, which its margin comes from.
    swap_free: u64,
    swap_at_start: Option<u64>,
    peak_over: u64,
    swap_filled: u64,
    peak_stall: Option<f64>,
    /// Why it no longer rides out, once it does not.
    ended: Option<RideEnd>,
}

/// What following one sample came to.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Followed {
    /// Whether protection rides the overrun out, stopping nothing for
    /// memory in use.
    pub(crate) riding: bool,
    /// The margin left: none once the ride-out ended, or under stall.
    pub(crate) left: Margin,
    /// The record of the overrun this sample ended.
    pub(crate) ended: Option<OverrunRecord>,
}

/// The overrun the monitor follows, if any.
#[derive(Debug, Default)]
pub(crate) struct Overruns {
    current: Option<Overrun>,
}

impl Overruns {
    /// Follow `sample`, taken at `now`, or `at` on the wall clock. A new
    /// overrun takes the margin `margin` gives, with the swap on disk free
    /// that margin comes from. While it rides out, `rides` says whether the
    /// running work frees what it runs past the plan within the margin left.
    pub(crate) fn follow(
        &mut self,
        (now, at): (Instant, UnixTime),
        sample: Option<&Sample>,
        margin: impl FnOnce() -> (u64, Margin),
        rides: impl FnOnce(Margin, u64) -> bool,
    ) -> Followed {
        // A failed reading tells nothing of the overrun, which neither ends
        // nor begins anew.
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
            (self.current).get_or_insert_with(|| Overrun::new((now, at), margin(), sample));
        overrun.observe(sample);
        if overrun.ended.is_none() {
            overrun.ended = overrun.ends(now, sample, rides);
        }
        Followed {
            riding: overrun.ended.is_none(),
            left: overrun.left(now, sample),
            ended: None,
        }
    }

    /// Tighten the overrun underway to the margin `margin` gives for the
    /// swap on disk free as it began, as reloaded settings set it. A reload
    /// never widens a margin the overrun began with.
    pub(super) fn reload(&mut self, margin: impl FnOnce(u64) -> Margin) {
        if let Some(overrun) = &mut self.current {
            let reloaded = margin(overrun.swap_free);
            overrun.margin = Margin {
                bytes: overrun.margin.bytes.min(reloaded.bytes),
                lasts: overrun.margin.lasts.min(reloaded.lasts),
            };
        }
    }
}

impl Overrun {
    fn new(
        (now, at): (Instant, UnixTime),
        (swap_free, margin): (u64, Margin),
        sample: &Sample,
    ) -> Self {
        Self {
            began: now,
            began_at: at,
            margin,
            swap_free,
            swap_at_start: sample.swap_used,
            peak_over: 0,
            swap_filled: 0,
            peak_stall: None,
            ended: None,
        }
    }

    fn observe(&mut self, sample: &Sample) {
        self.peak_over = self.peak_over.max(sample.over);
        let filled = (sample.swap_used.zip(self.swap_at_start))
            .map_or(0, |(used, start)| used.saturating_sub(start));
        self.swap_filled = self.swap_filled.max(filled);
        self.peak_stall = higher(self.peak_stall, sample.stall);
    }

    /// Why the ride-out ends at `now`, after `sample`, none while it goes
    /// on. Stall passing its stop level ends it whatever margin is left.
    fn ends(
        &self,
        now: Instant,
        sample: &Sample,
        rides: impl FnOnce(Margin, u64) -> bool,
    ) -> Option<RideEnd> {
        let left = self.left(now, sample);
        if self.margin.is_none() {
            Some(RideEnd::NoMargin)
        } else if sample.stalled {
            Some(RideEnd::Stall)
        } else if left.bytes == 0 || self.swap_short(sample) {
            Some(RideEnd::Swap)
        } else if left.lasts.is_zero() && sample.throttled.is_none() {
            Some(RideEnd::Time)
        } else if sample.throttled.is_none() && !rides(left, sample.over) {
            Some(RideEnd::Unpredicted)
        } else {
            None
        }
    }

    /// Whether a throttled `sample` finds no more swap on disk free than
    /// its ride keeps.
    fn swap_short(&self, sample: &Sample) -> bool {
        let free = self.swap_free.saturating_sub(self.swap_filled);
        (sample.throttled).is_some_and(|throttled| free <= throttled.keeps_free)
    }

    /// The margin left at `now`, after `sample`: what swap has yet to fill
    /// of it, for the time it has yet to last. Stall leaves none.
    fn left(&self, now: Instant, sample: &Sample) -> Margin {
        let spent = matches!(
            self.ended,
            Some(RideEnd::NoMargin | RideEnd::Stall | RideEnd::Swap | RideEnd::Time)
        );
        if spent || sample.stalled {
            return Margin::NONE;
        }
        Margin {
            bytes: self.margin.bytes.saturating_sub(self.swap_filled),
            lasts: (self.margin.lasts).saturating_sub(now.saturating_duration_since(self.began)),
        }
    }

    /// Its record, as a sample at `now` found memory back below its stop
    /// level.
    fn record(self, now: Instant) -> OverrunRecord {
        OverrunRecord {
            began: self.began_at,
            seconds: now.saturating_duration_since(self.began).as_secs(),
            peak_over: self.peak_over,
            margin_bytes: self.margin.bytes,
            margin_seconds: self.margin.lasts.as_secs(),
            swap_filled: self.swap_filled,
            peak_stall: (self.peak_stall).and_then(|stall| Percent::try_from(stall).ok()),
            ride: self.ended.unwrap_or(RideEnd::Recovered),
        }
    }
}

/// The margin an overrun has under `machine`, where `swap_free` bytes of
/// swap on disk were free as it began.
pub(crate) fn margin(machine: &crate::config::machine::Machine, swap_free: u64) -> Margin {
    let margin = machine.overrun_margin(swap_free);
    Margin {
        bytes: margin.bytes,
        lasts: margin.lasts,
    }
}

/// `percent` of `bytes`.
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

/// Keep `overrun`'s record, forgetting those older than [`KEPT`] at `now`.
pub(crate) fn record(tx: &Write<'_>, overrun: &OverrunRecord, now: UnixTime) {
    let writer = OverrunWriter::new();
    let expired: Vec<Key> = (tx.state().all::<OverrunKind>())
        .filter(|kept| now.duration_since(kept.began) >= KEPT)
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
