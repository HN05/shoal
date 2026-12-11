use super::*;

const GIB: u64 = 1 << 30;

fn sample(memory: MemoryState, disk_free: Option<u64>) -> HostSample {
    HostSample {
        memory,
        memory_room: Some(0),
        disk_free,
    }
}

fn reading(used_percent: u64, stall: Option<f64>) -> MemoryRead {
    let total = 100 * GIB;
    let stall = stall.map(|some_avg60| load::Stall {
        some_avg10: 0.0,
        some_avg60,
        full_avg10: 0.0,
    });
    MemoryRead::Read(load::MemoryReading {
        memory: load::Memory {
            total,
            available: total - used_percent * GIB,
        },
        swap: None,
        stall,
        swap_ins: None,
        work: None,
        pressure: load::MemoryPressure {
            critical: false,
            stalled: false,
            warning: true,
            safe: false,
        },
    })
}

#[test]
fn healthy_memory_and_disk_hold_nothing() {
    let settings = Overload::default();
    let held = machine_hold(
        sample(MemoryState::Healthy, Some(u64::MAX)),
        &reading(10, None),
        &settings,
    );
    assert_eq!(held, None);
}

#[test]
fn unhealthy_memory_names_its_reading_and_levels() {
    let settings = Overload::default();
    let held = machine_hold(
        sample(MemoryState::Unhealthy, Some(u64::MAX)),
        &reading(95, Some(12.5)),
        &settings,
    );
    let expected = HoldCause::Memory {
        used_percent: 95,
        stall_percent: Some(12),
        recovery: MemoryLevel {
            used_percent: settings.recovery.memory_used_percent,
            stall_percent: settings.recovery.memory_stall_percent,
        },
        stop: MemoryLevel {
            used_percent: settings.memory.used_percent,
            stall_percent: settings.memory.stall_percent,
        },
    };
    assert_eq!(held, Some(expected));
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
        stall: None,
    });
    let held = machine_hold(
        sample(MemoryState::Critical, Some(u64::MAX)),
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
        sample(MemoryState::Unhealthy, Some(free)),
        &reading(95, None),
        &settings,
    );
    let warning = settings.warning.disk_free_bytes();
    assert_eq!(held, Some(HoldCause::Disk { free, warning }));
}

#[test]
fn a_missing_reading_holds_as_a_reading() {
    let settings = Overload::default();
    let missing_disk = machine_hold(
        sample(MemoryState::Healthy, None),
        &reading(10, None),
        &settings,
    );
    let missing_memory = machine_hold(
        sample(MemoryState::Unavailable, Some(u64::MAX)),
        &MemoryRead::Failed,
        &settings,
    );
    assert_eq!(missing_disk, Some(HoldCause::Reading));
    assert_eq!(missing_memory, Some(HoldCause::Reading));
}
