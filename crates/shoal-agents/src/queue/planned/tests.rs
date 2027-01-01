use shoal_schedule::plan::Agents;

use super::*;

const NOW: UnixTime = UnixTime::from_seconds(1_798_000_000);
const GIB: u64 = 1 << 30;

fn conditions(now: UnixTime) -> Conditions {
    Conditions {
        now,
        room: Room {
            memory: 20 * GIB,
            swap: 0,
            millicores: None,
            free: 20 * GIB,
            agents: Agents {
                memory: 0,
                millicores: 0,
            },
            shared: Shared::default(),
        },
        assumed: 5 * GIB,
    }
}

fn waiting(id: &str, gib: u64) -> WaitingBuild {
    let build = Build {
        id: id.into(),
        request: RequestKey(id.into()),
        of: None,
        foretold: None,
        estimate: None,
        holds: 0,
    };
    let need = Build {
        estimate: Some(gib * GIB),
        ..build.clone()
    };
    WaitingBuild {
        build: Build {
            foretold: Some(Foretold {
                need: Need {
                    lasts: Some(Duration::from_secs(600)),
                    ..need.foreseen(0).need
                },
                takes: Some(Duration::from_secs(600)),
            }),
            ..build
        },
        paused: false,
        after_stop: false,
        ready: true,
    }
}

fn refuses_none(_: &[&QueueEntryId]) -> HashMap<QueueEntryId, HeldBy> {
    HashMap::new()
}

#[test]
fn a_build_that_another_limit_refuses_leaves_its_room_to_the_next() {
    let held = HeldBy::Memory {
        needed: 1,
        left: 0,
        whole_machine: false,
    };
    let outcomes = PlannedStarts::default().pass(
        &conditions(NOW),
        &[],
        &[waiting("job", 15), waiting("command", 15)],
        |starting| {
            let job = starting.iter().filter(|id| id.as_str() == "job");
            job.map(|id| ((*id).clone(), held.clone())).collect()
        },
    );
    let expected = [
        ("job".into(), Outcome::Refused(held)),
        ("command".into(), Outcome::Starts),
    ];
    assert_eq!(outcomes, expected);
}

#[test]
fn a_build_that_may_not_start_yet_keeps_its_room() {
    let recovering = WaitingBuild {
        ready: false,
        ..waiting("recovering", 15)
    };
    let entries = [recovering, waiting("next", 15)];
    let outcomes = PlannedStarts::default().pass(&conditions(NOW), &[], &entries, refuses_none);
    assert_eq!(outcomes[0].1, Outcome::Waits(Place::Start));
    assert!(matches!(
        &outcomes[1].1,
        Outcome::Waits(Place::Booked { .. })
    ));
}

#[test]
fn time_in_which_a_build_could_not_start_does_not_hold_it_up() {
    let overdue = |interrupted: bool| {
        let mut starts = PlannedStarts::default();
        let entries = [waiting("first", 15), waiting("held up", 15)];
        for minutes in 0..8_u64 {
            let now = NOW + Duration::from_secs(minutes * 60);
            let eligible = match interrupted && minutes == 7 {
                true => &entries[..1],
                false => &entries[..],
            };
            starts.pass(&conditions(now), &[], eligible, refuses_none);
        }
        let mut held_up = (starts.held_up)
            .remove(&RequestKey("held up".into()))
            .expect("it waited");
        let takes = Some(Duration::from_secs(600));
        let at = NOW + Duration::from_secs(11 * 60);
        held_up.found(at, takes).is_some()
    };
    assert!(overdue(false));
    assert!(!overdue(true));
}

#[test]
fn a_build_that_is_gone_is_forgotten_and_one_that_waits_for_others_is_not() {
    let mut starts = PlannedStarts::default();
    let entries = [waiting("started", 15), waiting("held up", 15)];
    starts.pass(&conditions(NOW), &[], &entries, refuses_none);
    starts.pass(&conditions(NOW), &[], &[], refuses_none);

    let [started, held_up] = ["started", "held up"].map(|id| RequestKey(id.into()));
    starts.keep(&HashSet::from([started.clone(), held_up.clone()]));
    assert!(starts.started.contains_key(&started));
    assert!(starts.held_up.contains_key(&held_up));

    starts.keep(&HashSet::from([held_up.clone()]));
    assert!(starts.started.is_empty());
    assert_eq!(starts.held_up.keys().collect::<Vec<_>>(), [&held_up]);
}

#[test]
fn a_job_granted_from_the_pool_keeps_the_time_it_was_held_up_there() {
    let mut starts = PlannedStarts::default();
    let first = waiting("first", 15);
    let pooled = waiting("pooled", 15);
    let granted = WaitingBuild {
        build: Build {
            id: "granted".into(),
            ..pooled.build.clone()
        },
        ..pooled.clone()
    };
    for (minutes, job) in [(0, &pooled), (5, &granted)] {
        let now = NOW + Duration::from_secs(minutes * 60);
        starts.pass(
            &conditions(now),
            &[],
            &[first.clone(), job.clone()],
            refuses_none,
        );
    }

    let held_up = starts.held_up.get_mut(&pooled.build.request).unwrap();
    let takes = Some(Duration::from_secs(4 * 60));
    let now = NOW + Duration::from_secs(5 * 60);
    assert_eq!(held_up.found(now, takes), Some(now));
}
