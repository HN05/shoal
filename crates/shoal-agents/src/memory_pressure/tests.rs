use super::*;
use crate::process::load::{Memory, Stall};

const POLL: Duration = Duration::from_secs(2);

/// The readings of #6151's report: a program outside Shoal stalls at a cap of
/// its own, with 42% of RAM in use.
fn reported() -> MemoryReading {
    let stall = |some_avg10, full_avg10| Stall {
        some_avg10,
        some_avg60: some_avg10,
        full_avg10,
    };
    let flow = |evictions, returned| load::Flow {
        evictions,
        reclaimed: 0,
        reclaimed_in_all: returned,
        returned,
        compactions: 0,
    };
    let reading = MemoryReading {
        memory: Memory {
            total: 14 << 30,
            available: 8 << 30,
        },
        swap: None,
        stall: Some(stall(8.66, 8.04)),
        swap_ins: Some(0),
        flow: Some(flow(0, 1 << 30)),
        work: Some(WorkMemory::Read {
            memory: Memory {
                total: 10 << 30,
                available: 8 << 30,
            },
            in_use: None,
            stall: Some(stall(0.0, 0.0)),
            throttled: true,
            flow: Some(flow(0, 0)),
        }),
        pressure: CALM,
        native: None,
    };
    let levels = Overload::default().memory_levels();
    let (machine, _) = reading.by_side(&levels);
    MemoryReading {
        pressure: machine,
        ..reading
    }
}

const CALM: MemoryPressure = MemoryPressure {
    critical: None,
    stalled: None,
    warning: false,
    safe: true,
};

#[cfg(target_os = "linux")]
#[test]
fn a_neighbour_at_its_own_cap_neither_stops_nor_holds_work() {
    let settings = Overload::default();
    let reading = reported();
    assert!(
        reading.pressure.stalled.is_some(),
        "stall alone would stop work"
    );
    let start = Instant::now();
    let mut samples = Judge::default();
    let first = judge(&mut samples, start, Some(&reading), &settings);
    let unproven = heeding(reading, Some(&first), &settings);
    assert_eq!(unproven.pressure, reading.pressure);
    let second = judge(&mut samples, start + POLL, Some(&reading), &settings);
    let heeded = heeding(reading, Some(&second), &settings);
    assert_eq!(heeded.pressure, CALM);
    assert_eq!(heeded.stall, None, "a hold would not show it");
}

#[test]
fn an_overdue_assessment_excuses_nothing() {
    let settings = Overload::default();
    let judged = Judged::default();
    let at = Instant::now();
    judged.publish(Some(judge(&mut Judge::default(), at, None, &settings)));
    assert!(judged.standing(at + POLL, POLL).is_some());
    assert!(judged.standing(at + POLL * 2, POLL).is_none());
    let reading = reported();
    assert_eq!(heeding(reading, None, &settings), reading);
}
