//! Keeps whether memory is short, as the overload monitor judges each sample,
//! for admission, whose single reading cannot tell a shortage from other
//! memory stall.
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use shoal_schedule::pressure::{Assessment, Flow, Host, Judge, Shortage, Side, Work};

use crate::Agents;
use crate::config::overload::Overload;
use crate::overload::sample_gap;
use crate::process::load::{self, MemoryPressure, MemoryReading, WorkMemory};

#[derive(Debug, Default)]
pub struct Judged(Mutex<Option<Assessment>>);

impl Judged {
    pub(crate) fn publish(&self, assessment: Option<Assessment>) {
        *self.0.lock().expect("assessments do not panic") = assessment;
    }

    /// The latest sample's at `now`, none once the next is overdue by `gap`:
    /// then every stall counts, as though memory were short.
    fn standing(&self, now: Instant, gap: Duration) -> Option<Assessment> {
        (*self.0.lock().expect("assessments do not panic"))
            .filter(|judged| now.saturating_duration_since(judged.at) <= gap)
    }
}

impl Agents {
    /// Whether memory is short as the latest sample judged it, none once the
    /// next is overdue under `settings`.
    pub fn memory_judged(&self, settings: &Overload) -> Option<Assessment> {
        self.memory_judged
            .standing(Instant::now(), sample_gap(settings))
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
        flow: flow.map(|flow| Flow {
            evictions: flow.evictions,
            reclaimed: flow.reclaimed,
            reclaimed_in_all: flow.reclaimed_in_all,
            returned: flow.returned,
            compactions: flow.compactions,
        }),
        past_limit: pressure.critical.is_some(),
        stalled: measures_stall.then_some(pressure.stalled.is_some()),
    }
}

#[cfg(test)]
mod tests;
