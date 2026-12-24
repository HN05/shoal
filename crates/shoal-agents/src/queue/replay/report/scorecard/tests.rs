use super::*;
use crate::queue::replay::report::{Grouped, KeyStops, Overruns, ProtectionStops, Room, Shares};

/// Three GiB-hours, in byte-seconds.
const THREE_GIB_HOURS: u128 = 3 * 3600 * (1 << 30);

/// Waits of `minutes` at the median and twice that at the 90th percentile.
fn stats(minutes: u64) -> Stats {
    Stats {
        count: 1,
        p50: minutes * 60,
        p90: minutes * 120,
        max: minutes * 120,
    }
}

/// A report whose every figure the scorecard reads differs from the rest.
fn report() -> Report {
    let mut report = Report {
        stops: 1,
        oom_kills: 7,
        pauses: 6,
        lost_seconds: 75,
        foreseen_stops: 4,
        too_large: 8,
        makespan: Some(500),
        finished: 12,
        unstarted: 13,
        unended: 14,
        completion_mean: BTreeMap::from([(WaitKind::Command, 14)]),
        protection: ProtectionStops {
            agents: 2,
            runs: BTreeMap::from([(
                "repo: ci.yml rust".to_owned(),
                KeyStops {
                    stops: 3,
                    repeated: 1,
                },
            )]),
        },
        overruns: Overruns {
            runs: 9,
            byte_seconds: 11,
        },
        past_ram: THREE_GIB_HOURS,
        waited_with_room: Grouped {
            overall: Some(Room {
                cpu: 120,
                memory: 900,
            }),
            by_kind: BTreeMap::new(),
        },
        cores_idle_beside_waits: Some(0.25),
        held_beside_idle_cores: BTreeMap::from([(WaitReason::Cpu, 80), (WaitReason::Memory, 40)]),
        completion: Grouped {
            overall: Some(stats(5)),
            by_kind: BTreeMap::from([(WaitKind::Job, stats(1)), (WaitKind::Command, stats(2))]),
        },
        ..Report::default()
    };
    report.usage.mean.overall = Some(Shares {
        cpu: 0.6,
        memory: 0.3,
    });
    report.waits.by_kind = BTreeMap::from([(WaitKind::Command, stats(3))]);
    report.waits.by_tier = BTreeMap::from([(Tier::Finishing, stats(4))]);
    report
}

#[test]
fn the_scorecard_takes_cpu_ci_jobs_waits_lost_work_and_swap_from_the_report() {
    let scorecard = Scorecard::of(&report());

    let expected = Scorecard {
        cpu_busy: Some(0.6),
        cores_idle_beside_waits: Some(0.25),
        waited_beside_idle_cores: 120,
        held_beside_idle_cores: BTreeMap::from([(WaitReason::Cpu, 80), (WaitReason::Memory, 40)]),
        ci_jobs: Some(stats(1)),
        waits_by_kind: BTreeMap::from([(WaitKind::Command, stats(3))]),
        waits_by_tier: BTreeMap::from([(Tier::Finishing, stats(4))]),
        to_end_by_kind: BTreeMap::from([(WaitKind::Job, stats(1)), (WaitKind::Command, stats(2))]),
        mean_to_end_by_kind: BTreeMap::from([(WaitKind::Command, 14)]),
        makespan: Some(500),
        finished: 12,
        unstarted: 13,
        unended: 14,
        too_large: 8,
        lost: Lost {
            stops: 1,
            protection_stops: 5,
            oom_kills: 7,
            overruns: 9,
            pauses: 6,
            seconds: 75,
            foreseen: 4,
        },
        in_swap: THREE_GIB_HOURS,
    };
    assert_eq!(scorecard, expected);
}

#[test]
fn the_scorecard_shows_cpu_and_ci_jobs_only_where_work_ran() {
    let text = Scorecard::of(&report()).render();
    for line in [
        "CPU busy            60%",
        "Idle beside waits   25.0% of the cores",
        "  memory            0m40s",
        "CI job to its end   p50 1m00s, p90 2m00s",
        "1 stops, 5 protection stops, 7 OOM kills, 9 overruns",
        "Done again          1m15s, 6 pauses, 4 stops foreseen",
        "Ended               12 finished, 8 too large, 13 never started, 14 never ended",
        "In swap             3.0 GiB·h past RAM",
    ] {
        assert!(text.contains(line), "{text}");
    }

    let idle = Scorecard::of(&Report::default()).render();
    assert!(!idle.contains("CPU busy"), "{idle}");
    assert!(!idle.contains("Idle beside waits"), "{idle}");
    assert!(!idle.contains("CI job"), "{idle}");
}
