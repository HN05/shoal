use proptest::prelude::*;

use super::*;
use recorded::{Counted, Row};

mod recorded;

const RECOVERY: u8 = 80;
const TOTAL: u64 = 1000;

const AMPLE: Side = Side {
    total: TOTAL,
    available: 700,
    flow: Some(Flow {
        evictions: 0,
        reclaimed: 0,
        reclaimed_in_all: 0,
        returned: 0,
        compactions: 0,
    }),
    past_limit: false,
    stalled: Some(false),
};

const STALLED: Side = Side {
    stalled: Some(true),
    ..AMPLE
};

/// `side` once the kernel evicted 1000 bytes.
fn counted(side: Side, evictions: u64, returned: u64, compactions: u64) -> Side {
    Side {
        flow: Some(Flow {
            evictions,
            reclaimed: 1000,
            reclaimed_in_all: 1000,
            returned,
            compactions,
        }),
        ..side
    }
}

/// The last assessment of `samples`, taken two seconds apart.
fn judged(samples: &[(Host, Work)]) -> Assessment {
    let start = Instant::now();
    let mut judge = Judge::default();
    let mut last = None;
    for (index, (host, work)) in samples.iter().enumerate() {
        let at = start + Duration::from_secs(2) * u32::try_from(index).unwrap();
        last = Some(judge.observe(at, *host, *work, RECOVERY));
    }
    last.expect("samples")
}

fn host(sides: [Side; 2]) -> Assessment {
    judged(&sides.map(|side| (Host::Read(side), Work::Unlimited)))
}

#[test]
fn stall_beside_ample_memory_is_harmless_and_names_its_cause() {
    let cause = |after| host([STALLED, after]).pressure;
    assert_eq!(
        cause(counted(STALLED, 0, 900, 5)),
        Pressure::Harmless(Cause::OwnCap)
    );
    assert_eq!(
        cause(counted(STALLED, 9, 100, 5)),
        Pressure::Harmless(Cause::Compaction)
    );
    assert_eq!(
        cause(counted(STALLED, 9, 100, 0)),
        Pressure::Harmless(Cause::Turnover)
    );
    assert_eq!(cause(STALLED), Pressure::Harmless(Cause::Unexplained));
}

/// However much reads available, on a machine of any size.
#[test]
fn evicted_memory_that_mostly_comes_back_harms() {
    let returning = |returned| {
        let large = |side| Side {
            total: 1 << 40,
            available: 1 << 39,
            ..side
        };
        let after = counted(large(STALLED), 9, returned, 0);
        host([large(STALLED), after]).pressure
    };
    let harmful = Pressure::Harmful {
        whose: Whose::Host,
        evidence: Evidence::ReadBack { returned: 500 },
    };
    assert_eq!(returning(500), harmful);
    assert_eq!(returning(499), Pressure::Harmless(Cause::Turnover));
}

#[test]
fn what_was_evicted_for_other_reasons_does_not_count_as_coming_back() {
    let after = |returned| {
        let flow = Flow {
            evictions: 9,
            reclaimed: 100,
            reclaimed_in_all: 1100,
            returned,
            compactions: 0,
        };
        let evicted = Side {
            flow: Some(flow),
            ..STALLED
        };
        host([STALLED, evicted]).pressure
    };
    assert_eq!(after(1049), Pressure::Harmless(Cause::Turnover));
    let evidence = Evidence::ReadBack { returned: 1050 };
    let whose = Whose::Host;
    assert_eq!(after(1050), Pressure::Harmful { whose, evidence });
}

/// Programs using a mapped file of 700 MiB under a cap of 600 MiB, and
/// anonymous memory past it, as though each ran beside 30 GiB to spare. The
/// first two seconds of each only evict.
#[test]
fn recorded_thrashing_counts_whatever_reads_available() {
    let thrashing = |name| {
        let (_, rows) = (recorded::THRASHING.iter().chain([&recorded::CODE]))
            .find(|(recorded, _)| *recorded == name)
            .expect("recorded");
        let start = Instant::now();
        let mut judge = Judge::default();
        let judged = rows.iter().map(|row| {
            let work = side(&row.work, 30 << 10, 100.0);
            let at = start + Duration::from_millis(row.millis);
            let judged = judge.observe(at, Host::Read(AMPLE), Work::Read(work), 80);
            (row.millis, judged.work.expect("read"))
        });
        (judged.filter(|(millis, _)| *millis > 8300)).collect::<Vec<_>>()
    };
    for name in ["work-thrashes", "code-past-limit"] {
        let found = thrashing(name);
        assert!(found.len() > 3, "{name}");
        for (millis, short) in found {
            let back = matches!(short, Shortage::Short(Evidence::ReadBack { .. }));
            assert!(back, "{name} at {millis}: {short:?}");
        }
    }
}

#[test]
fn stall_past_the_recovery_level_harms_where_the_side_evicts() {
    let used = |side| Side {
        available: 200,
        ..side
    };
    let evicts = |side| counted(side, 1, 0, 0);
    let (whose, evidence) = (Whose::Host, Evidence::InUse);
    assert_eq!(
        host([used(STALLED), used(evicts(STALLED))]).pressure,
        Pressure::Harmful { whose, evidence }
    );
    assert_eq!(
        host([used(AMPLE), used(AMPLE)]).pressure,
        Pressure::Tight { whose, evidence }
    );
    // A neighbour at its own cap on a busy machine.
    let neighbour = host([used(STALLED), used(counted(STALLED, 0, 900, 0))]);
    assert_eq!(neighbour.pressure, Pressure::Harmless(Cause::OwnCap));
}

/// Desktop's readings of 20 December 2026: Shoal's work reached its limit,
/// read just below its recovery level of 90% while stall passed the stop level
/// of 10%, and reached the limit again. The log has no counts, so the work
/// evicts only while it is at its limit, the least that can have happened.
#[test]
fn a_reading_between_two_shortages_keeps_the_stop_timer_running() {
    let start = Instant::now();
    let work = |used_permille: u64, full_stall: f64, evictions| Side {
        total: 1000,
        available: 1000 - used_permille,
        stalled: Some(full_stall >= 10.0),
        ..counted(AMPLE, evictions, 0, 0)
    };
    // Seconds after 03:24:06. Those at 2, 8 and 10 were logged.
    let samples = [
        (0, work(1000, 0.0, 0)),
        (2, work(1000, 0.36, 5)),
        (8, work(887, 9.65, 5)),
        (10, work(892, 19.31, 5)),
    ];
    let mut judge = Judge::default();
    let host = Host::Read(AMPLE);
    let mut last = None;
    for (seconds, side) in samples {
        let at = start + Duration::from_secs(seconds);
        last = Some(judge.observe(at, host, Work::Read(side), 90));
    }
    assert_eq!(
        last.unwrap().pressure,
        Pressure::Harmful {
            whose: Whose::Work,
            evidence: Evidence::InUse,
        }
    );
}

#[test]
fn a_shortage_ends_with_the_window_its_stall_covers() {
    let ended = counted(STALLED, 1, 0, 0);
    let short = |side| Side {
        available: 100,
        ..side
    };
    let mut samples = vec![
        (Host::Read(short(STALLED)), Work::Unlimited),
        (Host::Read(short(ended)), Work::Unlimited),
    ];
    samples.extend([(Host::Read(ended), Work::Unlimited); 4]);
    assert!(judged(&samples).host.heeds_stall());
    samples.push((Host::Read(ended), Work::Unlimited));
    assert!(!judged(&samples).host.heeds_stall());
}

#[test]
fn a_missing_reading_never_excuses_stall() {
    let uncounted = Side {
        flow: None,
        ..STALLED
    };
    let unknown = |missing| Pressure::Unknown(missing);
    assert_eq!(host([STALLED, uncounted]).pressure, unknown(Missing::Flow));
    let first = judged(&[(Host::Read(STALLED), Work::Unlimited)]);
    assert_eq!(first.pressure, unknown(Missing::Flow));
    let fell = host([counted(STALLED, 9, 0, 0), STALLED]);
    assert_eq!(fell.pressure, unknown(Missing::Flow));
    let unread = judged(&[(Host::Read(STALLED), Work::Unread); 3]);
    assert_eq!(unread.pressure, unknown(Missing::Work));
    assert!(unread.host.heeds_stall());
    let failed = judged(&[(Host::Unread, Work::Unlimited)]);
    assert_eq!(failed.pressure, unknown(Missing::Memory));
}

/// Each combination of machine stall, work stall and the work's reading, on
/// a machine with memory to spare.
#[test]
fn the_works_reading_decides_what_ample_machine_stall_means() {
    // Without counts, memory in use decides.
    let short_work = |side| Side {
        available: 0,
        flow: None,
        ..side
    };
    let harmful = Pressure::Harmful {
        whose: Whose::Work,
        evidence: Evidence::InUse,
    };
    let cases = [
        (AMPLE, Work::Unlimited, Pressure::Calm),
        (AMPLE, Work::Read(AMPLE), Pressure::Calm),
        (AMPLE, Work::Read(short_work(STALLED)), harmful),
        (AMPLE, Work::Unread, Pressure::Unknown(Missing::Work)),
        (
            STALLED,
            Work::Unlimited,
            Pressure::Harmless(Cause::Unexplained),
        ),
        (
            STALLED,
            Work::Read(AMPLE),
            Pressure::Harmless(Cause::Unexplained),
        ),
        (
            STALLED,
            Work::Read(STALLED),
            Pressure::Harmless(Cause::Unexplained),
        ),
        (STALLED, Work::Read(short_work(STALLED)), harmful),
        (STALLED, Work::Unread, Pressure::Unknown(Missing::Work)),
    ];
    for (side, work, expected) in cases {
        let judged = judged(&[(Host::Read(side), work); 3]);
        assert_eq!(judged.pressure, expected, "{side:?} {work:?}");
    }
}

#[test]
fn macos_judges_its_own_memory() {
    let pressure = |level| judged(&[(Host::Native(level), Work::Unlimited)]).pressure;
    let (whose, evidence) = (Whose::Host, Evidence::Native);
    assert_eq!(pressure(None), Pressure::Calm);
    assert_eq!(
        pressure(Some(NativePressure::Warning)),
        Pressure::Tight { whose, evidence }
    );
    assert_eq!(
        pressure(Some(NativePressure::Critical)),
        Pressure::Harmful { whose, evidence }
    );
}

fn side(counted: &Counted, total: u64, stop_percent: f64) -> Side {
    let Counted(used, stall, evictions, reclaimed, reclaimed_in_all, returned) = *counted;
    Side {
        total,
        available: total.saturating_sub(used),
        flow: Some(Flow {
            evictions,
            reclaimed,
            reclaimed_in_all,
            returned,
            compactions: 0,
        }),
        past_limit: false,
        stalled: Some(stall >= stop_percent),
    }
}

/// Every sample's pressure where stall passes its stop level, with the levels
/// of the most cautious load, `light`.
fn stalled_samples(name: &str, rows: &[Row]) -> Vec<Pressure> {
    const STOP: f64 = 3.0;
    let start = Instant::now();
    // These recordings put no cap on the work.
    let unlimited = ["work-thrashes-uncapped", "capped-neighbour-beside-reader"].contains(&name);
    let mut judge = Judge::default();
    rows.iter()
        .filter_map(|row| {
            let host = side(&row.host, 944, STOP);
            let work = match unlimited {
                true => Work::Unlimited,
                false => Work::Read(side(&row.work, 600, STOP)),
            };
            let at = start + Duration::from_millis(row.millis);
            let judged = judge.observe(at, Host::Read(host), work, 70);
            let work_stalls = matches!(work, Work::Read(work) if work.stalled == Some(true));
            let stalled = host.stalled == Some(true) || work_stalls;
            stalled.then_some(judged.pressure)
        })
        .collect()
}

#[test]
fn recorded_thrashing_is_harmful_from_the_first_sample_that_stalls() {
    for (name, rows) in recorded::THRASHING {
        let found = stalled_samples(name, rows);
        assert!(found.len() > 3, "{name} stalls");
        for pressure in found {
            assert!(
                matches!(pressure, Pressure::Harmful { .. }),
                "{name}: {pressure:?}"
            );
        }
    }
}

#[test]
fn recorded_stall_beside_ample_memory_never_harms() {
    let mut stalls = 0;
    for (name, rows) in recorded::HARMLESS {
        for pressure in stalled_samples(name, rows) {
            stalls += 1;
            assert!(
                matches!(pressure, Pressure::Harmless(_)),
                "{name}: {pressure:?}"
            );
        }
    }
    assert!(stalls > 5, "capped neighbours stall");
}

proptest! {
    /// Memory past its recovery level keeps every stall counting, unless the
    /// kernel's counts show that nothing was evicted.
    #[test]
    fn short_memory_heeds_stall(
        available in 0..=200u64,
        counts in prop::collection::vec(prop::option::of((0..5u64, 0..2000u64)), 1..5),
    ) {
        let samples: Vec<_> = (counts.iter())
            .map(|counts| {
                let flow = counts.map(|(evictions, returned)| Flow {
                    evictions,
                    reclaimed: 0,
                    reclaimed_in_all: 0,
                    returned,
                    compactions: 0,
                });
                (Host::Read(Side { available, flow, ..STALLED }), Work::Unlimited)
            })
            .collect();
        let shows_none = counts.len() > 1
            && counts.iter().all(Option::is_some)
            && counts[0].map(|it| it.0) == counts[counts.len() - 1].map(|it| it.0);
        let harmful = matches!(judged(&samples).pressure, Pressure::Harmful { .. });
        prop_assert!(harmful || shows_none);
    }
}
