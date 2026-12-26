use std::path::PathBuf;

use super::*;
use crate::capacity::DiskFree;
use crate::model::NativePressure;

const GIB: u64 = 1 << 30;

fn sample(memory: MemoryState, free: Option<u64>) -> HostSample {
    HostSample {
        memory,
        memory_room: Some(0),
        disk: free.map(|free| DiskFree {
            path: PathBuf::from("/workspaces"),
            free,
        }),
        outside_room: None,
        reserve_short: 0,
        lent: crate::capacity::Lent::default(),
        paced: true,
    }
}

fn stall(some_avg60: f64, full_avg10: f64) -> Option<load::Stall> {
    Some(load::Stall {
        some_avg10: 0.0,
        some_avg60,
        full_avg10,
    })
}

fn reading(used_percent: u64, stall: Option<load::Stall>) -> MemoryRead {
    let total = 100 * GIB;
    MemoryRead::Read(Box::new(load::MemoryReading {
        memory: load::Memory {
            total,
            available: total - used_percent * GIB,
        },
        swap: None,
        stall,
        swap_ins: None,
        flow: None,
        work: None,
        pressure: load::MemoryPressure {
            critical: None,
            stalled: None,
            warning: true,
            safe: false,
        },
        native: None,
    }))
}

#[test]
fn healthy_memory_and_disk_hold_nothing() {
    let settings = Overload::default();
    let held = machine_hold(
        &sample(MemoryState::Healthy, Some(u64::MAX)),
        &reading(10, None),
        &settings,
    );
    assert_eq!(held, None);
}

#[test]
fn unhealthy_memory_names_its_reading_and_levels() {
    let settings = Overload::default();
    let held = machine_hold(
        &sample(MemoryState::Unhealthy, Some(u64::MAX)),
        &reading(95, stall(12.5, 3.0)),
        &settings,
    );
    let expected = HoldCause::Memory {
        used_percent: 95,
        stall_percent: Some(12),
        full_stall_percent: Some(3),
        opens: OpenLevels {
            used_percent: settings.recovery.memory_used_percent,
            stall_percent: settings.recovery.memory_stall_percent,
            full_stall_percent: settings.warning.memory_stall_percent,
        },
        stop: MemoryLevel {
            used_percent: settings.memory.used_percent,
            stall_percent: settings.memory.stall_percent,
        },
    };
    assert_eq!(held, Some(expected));
}

/// Every task's ten-second stall past its warning level holds admission
/// while memory in use and the minute's stall read low.
#[test]
fn a_ten_second_stall_names_its_reading_and_its_level() {
    let settings = Overload::default();
    let held = machine_hold(
        &sample(MemoryState::Unhealthy, Some(u64::MAX)),
        &reading(40, stall(0.8, 4.0)),
        &settings,
    );
    let Some(HoldCause::Memory {
        full_stall_percent,
        opens,
        ..
    }) = held
    else {
        panic!("{held:?}");
    };
    assert_eq!(full_stall_percent, Some(4));
    assert_eq!(
        opens.full_stall_percent,
        settings.warning.memory_stall_percent
    );
}

/// Memory reads healthy only below the warning's use level too.
#[test]
fn admission_opens_below_the_lower_of_the_recovery_and_warning_use() {
    let mut settings = Overload::default();
    settings.warning.memory_used_percent = settings.recovery.memory_used_percent - 5;
    let held = machine_hold(
        &sample(MemoryState::Unhealthy, Some(u64::MAX)),
        &reading(95, None),
        &settings,
    );
    let Some(HoldCause::Memory { opens, .. }) = held else {
        panic!("{held:?}");
    };
    assert_eq!(opens.used_percent, settings.warning.memory_used_percent);
}

#[test]
fn the_work_under_its_limit_counts_where_it_uses_more() {
    let settings = Overload::default();
    let MemoryRead::Read(mut read) = reading(40, None) else {
        unreachable!()
    };
    read.work = Some(load::WorkMemory::Read {
        memory: load::Memory {
            total: 10 * GIB,
            available: GIB,
        },
        in_use: Some(9 * GIB),
        stall: None,
        throttled: false,
        flow: None,
    });
    let held = machine_hold(
        &sample(MemoryState::Critical, Some(u64::MAX)),
        &MemoryRead::Read(read),
        &settings,
    );
    assert!(
        matches!(
            held,
            Some(HoldCause::Memory {
                used_percent: 90,
                ..
            })
        ),
        "{held:?}"
    );
}

#[test]
fn low_disk_names_what_is_free_before_memory() {
    let settings = Overload::default();
    let free = settings.warning.disk_free_bytes() - 1;
    let held = machine_hold(
        &sample(MemoryState::Unhealthy, Some(free)),
        &reading(95, None),
        &settings,
    );
    let opens = settings.warning.disk_free_bytes();
    let path = PathBuf::from("/workspaces");
    assert_eq!(held, Some(HoldCause::Disk { path, free, opens }));
}

/// Disk reads healthy only at or above the stop space too, which a
/// configuration may set above the warning's.
#[test]
fn a_disk_hold_opens_at_the_higher_of_the_warning_and_stop_space() {
    let mut settings = Overload::default();
    settings.disk.stop_free_gib = (settings.warning.disk_free_bytes() >> 30) + 2;
    let free = settings.warning.disk_free_bytes() + GIB;
    let held = machine_hold(
        &sample(MemoryState::Healthy, Some(free)),
        &reading(10, None),
        &settings,
    );
    let opens = settings.disk.stop_free_bytes();
    let path = PathBuf::from("/workspaces");
    assert_eq!(held, Some(HoldCause::Disk { path, free, opens }));
}

/// macOS's own level decides its memory, whatever Shoal's levels read.
#[test]
fn macos_pressure_holds_by_its_level() {
    let settings = Overload::default();
    let MemoryRead::Read(mut read) = reading(40, None) else {
        unreachable!()
    };
    read.native = Some(NativePressure::Warning);
    let held = machine_hold(
        &sample(MemoryState::Unhealthy, Some(u64::MAX)),
        &MemoryRead::Read(read),
        &settings,
    );
    let pressure = NativePressure::Warning;
    assert_eq!(held, Some(HoldCause::NativeMemory { pressure }));
}

/// An unread disk holds nothing, as a failed read of a removed
/// workspace's path must not hold the machine.
#[test]
fn a_missing_reading_names_it_and_an_unread_disk_holds_nothing() {
    let settings = Overload::default();
    let unread_disk = machine_hold(
        &sample(MemoryState::Healthy, None),
        &reading(10, None),
        &settings,
    );
    let missing_memory = machine_hold(
        &sample(
            MemoryState::Unavailable(MissingReading::WorkMemory),
            Some(u64::MAX),
        ),
        &reading(10, None),
        &settings,
    );
    assert_eq!(unread_disk, None);
    let reading = MissingReading::WorkMemory;
    assert_eq!(missing_memory, Some(HoldCause::Reading { reading }));
}
