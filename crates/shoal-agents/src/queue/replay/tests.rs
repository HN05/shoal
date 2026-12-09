use super::*;
use crate::queue::waits::{Hold, QueueWait, Started, WaitRank};
use proptest::prelude::*;

const GIB: u64 = 1 << 30;
const START: i64 = 1_000_000;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(START + seconds)
}

/// A horizon past every limit that time moves in the queue: pauses end and
/// agents warm up. A replay of work that cannot all fit runs that long, so
/// one of the full [`HORIZON`] makes a property slow.
const PAST_LIMITS: Duration = Duration::from_secs(3 * 60 * 60);

fn minutes(minutes: u64) -> Duration {
    Duration::from_secs(minutes * 60)
}

/// An agent's launch in a new space of its own, arriving `seconds` in,
/// which holds 1 GiB until the replay ends.
fn launch(name: &str, seconds: i64) -> Arrival {
    Arrival {
        id: name.to_owned().into(),
        kind: WaitKind::Launch,
        space: Some(name.to_owned().into()),
        priority: Priority::NORMAL,
        tier: Tier::New,
        at: at(seconds),
        light: false,
        estimate: GIB,
        peak: GIB,
        runs_for: None,
    }
}

/// A command of the finishing space `space`, arriving `seconds` in, that
/// holds `gib` GiB for `runs_for`.
fn build(space: &str, seconds: i64, gib: u64, runs_for: Duration) -> Arrival {
    Arrival {
        id: format!("{space} build").into(),
        kind: WaitKind::Command,
        space: Some(space.to_owned().into()),
        tier: Tier::Finishing,
        estimate: gib * GIB,
        peak: gib * GIB,
        runs_for: Some(runs_for),
        ..launch(space, seconds)
    }
}

/// What 2026-12-08 showed on `fedora`: a build of a space with an open PR
/// that does not fit waits, while new agents ranked below it start in the
/// memory it cannot use yet.
#[test]
fn a_build_that_does_not_fit_waits_while_new_agents_start_behind_it() {
    let mut arrivals = vec![build("lint", 0, 2, minutes(240))];
    arrivals.extend((0..8).map(|n| launch(&format!("early {n}"), 0)));
    arrivals.push(build("finishing", 60, 15, minutes(20)));
    arrivals.extend((1..=6).map(|n| launch(&format!("late {n}"), n * 600)));
    let recording = Recording {
        memory: 20 * GIB,
        arrivals,
    };

    let report = replay(&recording, HORIZON);

    let commands = report.waits.by_kind[&WaitKind::Command];
    let launches = report.waits.by_kind[&WaitKind::Launch];
    assert_eq!(launches.count, 14);
    assert!(
        commands.max >= minutes(200).as_secs() && launches.max < minutes(5).as_secs(),
        "{}",
        report.render()
    );
    assert!(report.waits.held[&WaitReason::Memory] >= minutes(200).as_secs());
    assert!(report.idle_memory > 0, "{}", report.render());
}

/// Launches keep their tier however long they wait, so a finishing build
/// that arrives later takes the memory first.
#[test]
fn launches_that_waited_for_hours_start_after_a_later_finishing_build() {
    let running = Arrival {
        tier: Tier::New,
        ..build("running", 0, 20, minutes(120))
    };
    let mut arrivals = vec![running];
    arrivals.extend((0..4).map(|n| launch(&format!("launch {n}"), 0)));
    arrivals.push(build("finishing", 90 * 60, 18, minutes(10)));
    let recording = Recording {
        memory: 20 * GIB,
        arrivals,
    };

    let report = replay(&recording, HORIZON);

    let finishing = report.waits.by_tier[&Tier::Finishing];
    let launches = report.waits.by_kind[&WaitKind::Launch];
    assert!(
        finishing.max <= minutes(31).as_secs() && launches.median >= minutes(120).as_secs(),
        "{}",
        report.render()
    );
}

#[test]
fn higher_ranked_work_pauses_a_lower_ranked_command_and_resumes_it() {
    let low = Arrival {
        tier: Tier::New,
        ..build("new", 0, 12, minutes(30))
    };
    let recording = Recording {
        memory: 20 * GIB,
        arrivals: vec![low, build("finishing", 60, 12, minutes(8))],
    };

    let report = replay(&recording, HORIZON);

    assert_eq!((report.pauses, report.stops), (1, 0), "{}", report.render());
    assert_eq!(report.finished, 2);
    let finishing = report.waits.by_tier[&Tier::Finishing];
    assert!(finishing.max < 60, "{}", report.render());
}

#[test]
fn recorded_waits_count_by_the_tier_their_rank_rose_from() {
    let wait = |entry: &str, base: Tier, queued: i64, holds: Vec<Hold>| QueueWait {
        entry: entry.to_owned().into(),
        kind: WaitKind::Command,
        repository: None,
        space: None,
        run: None,
        rank: Some(WaitRank {
            priority: Priority::NORMAL,
            tier: Tier::Finishing,
            base,
            first: None,
        }),
        light: false,
        memory: None,
        queued_at: at(queued),
        holds,
    };
    let memory = |seconds| Hold {
        reason: WaitReason::Memory,
        seconds,
    };
    let started = [
        Started {
            at: at(3600),
            wait: wait("aged", Tier::New, 0, vec![memory(3000)]),
        },
        Started {
            at: at(3600),
            wait: wait("built", Tier::Finishing, 3540, vec![memory(60)]),
        },
    ];

    let waits = Waits::recorded(&started);

    assert_eq!(waits.by_tier[&Tier::New].max, 3600);
    assert_eq!(waits.by_tier[&Tier::Finishing].max, 60);
    assert_eq!(waits.held[&WaitReason::Memory], 3060);
    let text = waits.render();
    assert!(text.contains("new") && text.contains("1h00m"), "{text}");
}

fn arrivals() -> impl Strategy<Value = Vec<Arrival>> {
    let kind = prop_oneof![
        Just(WaitKind::Launch),
        Just(WaitKind::Restore),
        Just(WaitKind::Job),
        Just(WaitKind::Review),
        Just(WaitKind::Command),
        Just(WaitKind::SeedBuild),
    ];
    let tier = prop_oneof![
        Just(Tier::New),
        Just(Tier::Started),
        Just(Tier::Finishing),
        Just(Tier::Checking),
    ];
    let priority = prop_oneof![
        Just(Priority::LOW),
        Just(Priority::NORMAL),
        Just(Priority::URGENT)
    ];
    let arrival = (
        kind,
        tier,
        priority,
        (0..4u8, 0..3600i64),
        (0..16u64, 0..16u64),
        (1..30u64, any::<bool>()),
    );
    let arrival = arrival.prop_map(
        |(kind, tier, priority, (space, at_), (estimate, peak), (runs_for, light))| {
            let agent = matches!(kind, WaitKind::Launch | WaitKind::Restore);
            Arrival {
                id: String::new().into(),
                kind,
                space: Some(format!("space {space}").into()),
                priority,
                tier,
                at: at(at_),
                light: agent && light,
                estimate: estimate * GIB,
                peak: peak * GIB,
                runs_for: (!agent).then(|| minutes(runs_for)),
            }
        },
    );
    proptest::collection::vec(arrival, 1..12).prop_map(|mut arrivals| {
        for (n, arrival) in arrivals.iter_mut().enumerate() {
            arrival.id = format!("entry {n}").into();
        }
        arrivals
    })
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// With memory enough for everything, nothing waits for memory.
    #[test]
    fn with_ample_memory_nothing_waits_for_memory(arrivals in arrivals()) {
        let recording = Recording { memory: 1 << 50, arrivals };

        let report = replay(&recording, HORIZON);

        prop_assert_eq!(report.waits.held.get(&WaitReason::Memory), None);
        prop_assert_eq!(report.idle_memory, 0);
        prop_assert_eq!(report.unstarted, 0);
    }

    /// A replay depends on its recording alone.
    #[test]
    fn replaying_a_recording_twice_reports_the_same(
        arrivals in arrivals(),
        gib in 4..64u64,
    ) {
        let recording = Recording { memory: gib * GIB, arrivals };

        prop_assert_eq!(
            replay(&recording, PAST_LIMITS),
            replay(&recording, PAST_LIMITS)
        );
    }
}
