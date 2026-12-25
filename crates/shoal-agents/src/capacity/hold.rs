use super::{HostSample, MemoryRead, MemoryState, disk_low};
use crate::config::overload::Overload;
use crate::model::{HoldCause, MemoryLevel, MissingReading, OpenLevels};
use crate::process::load;

pub fn machine_hold(
    sample: &HostSample,
    memory: &MemoryRead,
    settings: &Overload,
) -> Option<HoldCause> {
    if let Some(disk) = (sample.disk.as_ref()).filter(|disk| disk_low(Some(disk), settings)) {
        let opens = (settings.warning.disk_free_bytes()).max(settings.disk.stop_free_bytes());
        return Some(HoldCause::Disk {
            path: disk.path.clone(),
            free: disk.free,
            opens,
        });
    }
    match (sample.memory, memory) {
        (MemoryState::Healthy, _) => None,
        (MemoryState::Unavailable(reading), _) => Some(HoldCause::Reading { reading }),
        (_, MemoryRead::Read(reading)) => Some(memory_cause(reading, settings)),
        (_, MemoryRead::Off | MemoryRead::Failed) => Some(HoldCause::Reading {
            reading: MissingReading::Memory,
        }),
    }
}

/// macOS's own level decides where it is past normal.
fn memory_cause(reading: &load::MemoryReading, settings: &Overload) -> HoldCause {
    match reading.native {
        Some(pressure) => HoldCause::NativeMemory { pressure },
        None => level_cause(reading, settings),
    }
}

fn level_cause(reading: &load::MemoryReading, settings: &Overload) -> HoldCause {
    let (work_memory, work_stall) = match reading.work {
        Some(load::WorkMemory::Read { memory, stall, .. }) => (Some(memory), stall),
        Some(load::WorkMemory::Unread) | None => (None, None),
    };
    let used = (std::iter::once(reading.memory).chain(work_memory))
        .map(load::Memory::used_percent)
        .fold(0.0, f64::max);
    let stalls = || reading.stall.into_iter().chain(work_stall);
    let most = |average: fn(&load::Stall) -> f64| {
        stalls()
            .map(|stall| average(&stall))
            .reduce(f64::max)
            .map(percent)
    };
    HoldCause::Memory {
        used_percent: percent(used),
        stall_percent: most(|stall| stall.some_avg60),
        full_stall_percent: most(|stall| stall.full_avg10),
        opens: open_levels(settings),
        stop: MemoryLevel {
            used_percent: settings.memory.used_percent,
            stall_percent: settings.memory.stall_percent,
        },
    }
}

fn open_levels(settings: &Overload) -> OpenLevels {
    OpenLevels {
        used_percent: (settings.recovery.memory_used_percent)
            .min(settings.warning.memory_used_percent),
        stall_percent: settings.recovery.memory_stall_percent,
        full_stall_percent: settings.warning.memory_stall_percent,
    }
}

fn percent(value: f64) -> u8 {
    value.clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests;
