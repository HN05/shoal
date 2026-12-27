use shoal_schedule::pressure::{Cause, Evidence, Missing, Pressure};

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
    judged.publish(Some(Sampled {
        judged: judge(&mut Judge::default(), at, None, &settings),
        headroom: headroom(at, None, &settings),
        overlap: None,
    }));
    assert!(judged.standing(at + POLL, POLL).is_some());
    assert!(judged.standing(at + POLL * 2, POLL).is_none());
    let reading = reported();
    assert_eq!(heeding(reading, None, &settings), reading);
}

#[cfg(target_os = "linux")]
#[test]
fn headroom_ends_at_the_stop_level_and_tells_no_limit_from_an_unread_one() {
    let settings = Overload::default();
    let stop = settings.memory.used_percent;
    let of = |reading: Option<&MemoryReading>| {
        let left = headroom(Instant::now(), reading, &settings);
        (left.host, left.work)
    };
    let mut reading = reported();
    let host = Room::below(stop, 14 << 30, 8 << 30);
    assert_eq!(
        of(Some(&reading)),
        (host, Room::below(stop, 10 << 30, 8 << 30))
    );
    reading.work = None;
    assert_eq!(of(Some(&reading)), (host, Room::Unlimited));
    reading.work = Some(WorkMemory::Unread);
    assert_eq!(of(Some(&reading)), (host, Room::Unread));
    assert_eq!(of(None), (Room::Unread, Room::Unread));
}

fn judged(host: Shortage, work: Option<Shortage>) -> Assessment {
    Assessment {
        at: Instant::now(),
        host,
        work,
        pressure: Pressure::Calm,
    }
}

#[test]
fn a_missing_reading_tells_nothing_unless_the_other_side_is_short() {
    let short = Shortage::Short(Evidence::InUse);
    let ample = Shortage::Ample(Cause::Unexplained);
    let unknown = Shortage::Unknown(Missing::Work);
    let cases = [
        (ample, None, Some(false)),
        (ample, Some(ample), Some(false)),
        (ample, Some(short), Some(true)),
        (short, Some(unknown), Some(true)),
        (ample, Some(unknown), None),
        (unknown, None, None),
    ];
    for (host, work, expected) in cases {
        assert_eq!(is_short(&judged(host, work)), expected, "{host:?} {work:?}");
    }
}

#[test]
fn an_overlap_needs_every_sides_counts() {
    let settings = Overload::default();
    let flows = |reading: &MemoryReading| {
        let judged = judge(
            &mut Judge::default(),
            Instant::now(),
            Some(reading),
            &settings,
        );
        overlap_sample(&judged, Some(reading), Runs::new()).flows
    };
    let read = reported();
    assert!(flows(&read).is_some_and(|flows| flows.work.is_some()));
    let unlimited = MemoryReading { work: None, ..read };
    assert!(flows(&unlimited).is_some_and(|flows| flows.work.is_none()));
    let work = Some(WorkMemory::Unread);
    assert_eq!(flows(&MemoryReading { work, ..read }), None);
    assert_eq!(flows(&MemoryReading { flow: None, ..read }), None);
}

#[tokio::test]
async fn admission_plans_no_work_into_swap_once_that_hurt() {
    let fixture = crate::stand_in::Fixture::new().await;
    let agents = &fixture.agents;
    let settings = Overload::default();
    assert!(agents.may_plan_overlap(&settings));

    let at = Instant::now();
    let publish = |reads_back| {
        agents.memory_judged.publish(Some(Sampled {
            judged: judge(&mut Judge::default(), at, None, &settings),
            headroom: headroom(at, None, &settings),
            overlap: Some(Seen {
                overlap: overlap::Overlap::Unknown(overlap::Unclear::Pace),
                pace: None,
                reads_back: Some(reads_back),
                runs: 2,
            }),
        }));
    };
    publish(true);
    assert!(!agents.may_plan_overlap(&settings), "pages come back");
    publish(false);
    assert!(agents.may_plan_overlap(&settings));

    let hurt = crate::measurements::Overlapped {
        at: UnixTime::now(),
        hurt: true,
    };
    agents
        .keep_measured(move |measured| measured.overlapped(hurt))
        .await;
    assert!(!agents.may_plan_overlap(&settings));
}
