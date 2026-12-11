use super::{Disk, HostSample, MemoryRead, MemoryState, disk};
use crate::config::overload::Overload;
use crate::model::{HoldCause, MemoryLevel};
use crate::process::load;

/// What holds every heavy start on the machine whose memory and disk
/// `sample` reads, from the `memory` it read under `settings`: memory that
/// reads anything but healthy, low disk, or a reading that is missing.
pub fn machine_hold(
    sample: HostSample,
    memory: &MemoryRead,
    settings: &Overload,
) -> Option<HoldCause> {
    let Some(free) = sample.disk_free else {
        return Some(HoldCause::Reading);
    };
    if disk(Some(free), settings) != Disk::Healthy {
        return Some(HoldCause::Disk {
            free,
            warning: settings.warning.disk_free_bytes(),
        });
    }
    match (sample.memory, memory) {
        (MemoryState::Healthy, _) => None,
        (MemoryState::Unavailable, _) => Some(HoldCause::Reading),
        (_, MemoryRead::Read(reading)) => Some(memory_cause(reading, settings)),
        (_, MemoryRead::Off | MemoryRead::Failed) => Some(HoldCause::Reading),
    }
}

/// The hold of memory that `reading` shows unhealthy: the most in use and
/// stalled of the machine's memory and the work's under its limit, against
/// the recovery levels admission waits for and the stop levels.
fn memory_cause(reading: &load::MemoryReading, settings: &Overload) -> HoldCause {
    let (work_memory, work_stall) = match reading.work {
        Some(load::WorkMemory::Read { memory, stall }) => (Some(memory), stall),
        Some(load::WorkMemory::Unread) | None => (None, None),
    };
    let used = (std::iter::once(reading.memory).chain(work_memory))
        .map(load::Memory::used_percent)
        .fold(0.0, f64::max);
    let stall = (reading.stall.into_iter().chain(work_stall))
        .map(|stall| stall.some_avg60)
        .reduce(f64::max);
    HoldCause::Memory {
        used_percent: percent(used),
        stall_percent: stall.map(percent),
        recovery: MemoryLevel {
            used_percent: settings.recovery.memory_used_percent,
            stall_percent: settings.recovery.memory_stall_percent,
        },
        stop: MemoryLevel {
            used_percent: settings.memory.used_percent,
            stall_percent: settings.memory.stall_percent,
        },
    }
}

/// A percentage as a whole number, rounded down so a reading just short
/// of a level never shows at it.
fn percent(value: f64) -> u8 {
    value.clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests;
