//! Keeps whether memory is short, as the overload monitor judges each sample,
//! for admission, whose single reading cannot tell a shortage from other
//! memory stall.
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use shoal_schedule::{
    headroom::{Headroom, Room},
    overlap::{self, Flows, Runs, Seen},
    pressure::{Assessment, Flow, Host, Judge, Shortage, Side, Work},
};

use crate::config::overload::Overload;
use crate::overload::sample_gap;
use crate::process::load::{self, MemoryPressure, MemoryReading, WorkMemory};
use crate::time::UnixTime;
use crate::{Agents, capacity};

#[derive(Debug, Default)]
pub struct Judged(Mutex<Option<Sampled>>);

/// What one sample says of memory.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sampled {
    pub judged: Assessment,
    pub headroom: Headroom,
    /// None while memory is not known to be short.
    pub overlap: Option<Seen>,
}

impl Judged {
    pub(crate) fn publish(&self, sampled: Option<Sampled>) {
        *self.0.lock().expect("samples do not panic") = sampled;
    }

    /// The latest sample's at `now`, none once the next is overdue by `gap`:
    /// then every stall counts, as though memory were short.
    fn standing(&self, now: Instant, gap: Duration) -> Option<Sampled> {
        (*self.0.lock().expect("samples do not panic"))
            .filter(|sampled| now.saturating_duration_since(sampled.judged.at) <= gap)
    }
}

impl Agents {
    /// Whether memory is short as the latest sample judged it, none once the
    /// next is overdue under `settings`.
    pub fn memory_judged(&self, settings: &Overload) -> Option<Assessment> {
        self.memory_judged
            .standing(Instant::now(), sample_gap(settings))
            .map(|sampled| sampled.judged)
    }

    /// The bytes that work could still take when the latest sample was read,
    /// none once the next is overdue under `settings`.
    pub fn memory_headroom(&self, settings: &Overload) -> Option<Headroom> {
        self.memory_judged
            .standing(Instant::now(), sample_gap(settings))
            .map(|sampled| sampled.headroom)
    }

    /// What sharing memory through swap did to the running work by the latest
    /// sample, none once the next is overdue under `settings`.
    fn overlap_seen(&self, settings: &Overload) -> Option<Seen> {
        self.memory_judged
            .standing(Instant::now(), sample_gap(settings))
            .and_then(|sampled| sampled.overlap)
    }

    /// Whether admission may plan work into swap: not while the running work
    /// reads back what was evicted, nor while the latest overlaps this machine
    /// measured hurt.
    pub(crate) fn may_plan_overlap(&self, settings: &Overload) -> bool {
        let hurt = (self.measured()).map_or_else(Vec::new, |it| it.hurt(UnixTime::now()));
        overlap::may_plan(self.overlap_seen(settings), &hurt)
    }
}

/// Judge `reading`, taken at `at`, after the samples `judge` saw before.
pub(crate) fn judge(
    judge: &mut Judge,
    at: Instant,
    reading: Option<&MemoryReading>,
    settings: &Overload,
) -> Assessment {
    let (host, work) = match reading {
        Some(reading) => sides(reading, settings),
        None => (Host::Unread, Work::Unlimited),
    };
    judge.observe(at, host, work, settings.recovery.memory_used_percent)
}

/// What `reading`, taken at `at`, leaves below the level past which memory in
/// use stops work. macOS judges its own memory, so there the machine leaves
/// what is below the warning level, and nothing once macOS reports pressure.
pub(crate) fn headroom(
    at: Instant,
    reading: Option<&MemoryReading>,
    settings: &Overload,
) -> Headroom {
    let stop = settings.memory.used_percent;
    let below =
        |percent, memory: load::Memory| Room::below(percent, memory.total, memory.available);
    let Some(reading) = reading else {
        return Headroom {
            at,
            host: Room::Unread,
            work: Room::Unread,
        };
    };
    let host = match (cfg!(target_os = "macos"), reading.native) {
        (true, Some(_)) => Room::Bytes(0),
        (true, None) => below(settings.warning.memory_used_percent, reading.memory),
        (false, _) => below(stop, reading.memory),
    };
    let work = match reading.work {
        Some(WorkMemory::Read { memory, .. }) => below(stop, memory),
        Some(WorkMemory::Unread) => Room::Unread,
        None => Room::Unlimited,
    };
    Headroom { at, host, work }
}

/// The running work `runs` beside what `reading` says of memory, which
/// `judged` judged.
pub(crate) fn overlap_sample(
    judged: &Assessment,
    reading: Option<&MemoryReading>,
    runs: Runs,
) -> overlap::Sample {
    overlap::Sample {
        at: judged.at,
        runs,
        cores: f64::from(capacity::cores()),
        flows: reading.and_then(flows),
        short: is_short(judged),
    }
}

/// None where a side's counts are missing.
fn flows(reading: &MemoryReading) -> Option<Flows> {
    let work = match reading.work {
        Some(WorkMemory::Read { flow, .. }) => Some(counted(flow?)),
        Some(WorkMemory::Unread) => return None,
        None => None,
    };
    Some(Flows {
        host: counted(reading.flow?),
        work,
    })
}

/// Whether memory is short on either side, none while a missing reading
/// leaves it open.
pub(crate) fn is_short(judged: &Assessment) -> Option<bool> {
    let sides = [Some(judged.host), judged.work];
    let any = |is: fn(&Shortage) -> bool| sides.iter().flatten().any(is);
    match any(|side| matches!(side, Shortage::Short(_))) {
        true => Some(true),
        false => (!any(|side| matches!(side, Shortage::Unknown(_)))).then_some(false),
    }
}

/// `reading` without the stall that `judged` finds harmless.
pub fn heeding(
    reading: MemoryReading,
    judged: Option<&Assessment>,
    settings: &Overload,
) -> MemoryReading {
    let Some(judged) = judged else {
        return reading;
    };
    let work = judged.work.is_none_or(Shortage::heeds_stall);
    reading.heeding(&settings.memory_levels(), judged.host.heeds_stall(), work)
}

fn sides(reading: &MemoryReading, settings: &Overload) -> (Host, Work) {
    let (host, work) = reading.by_side(&settings.memory_levels());
    let host = match cfg!(target_os = "macos") {
        true => Host::Native(reading.native),
        false => Host::Read(side(
            reading.memory,
            reading.stall.is_some(),
            reading.flow,
            host,
        )),
    };
    let work = match (reading.work, work) {
        (
            Some(WorkMemory::Read {
                memory,
                stall,
                flow,
                ..
            }),
            Some(pressure),
        ) => Work::Read(side(memory, stall.is_some(), flow, pressure)),
        (Some(_), _) => Work::Unread,
        (None, _) => Work::Unlimited,
    };
    (host, work)
}

fn side(
    memory: load::Memory,
    measures_stall: bool,
    flow: Option<load::Flow>,
    pressure: MemoryPressure,
) -> Side {
    Side {
        total: memory.total,
        available: memory.available,
        flow: flow.map(counted),
        past_limit: pressure.critical.is_some(),
        stalled: measures_stall.then_some(pressure.stalled.is_some()),
    }
}

fn counted(flow: load::Flow) -> Flow {
    Flow {
        evictions: flow.evictions,
        reclaimed: flow.reclaimed,
        reclaimed_in_all: flow.reclaimed_in_all,
        returned: flow.returned,
        compactions: flow.compactions,
    }
}

#[cfg(test)]
mod tests;
