use super::*;

const GIB: u64 = 1 << 30;
const MINUTE: Duration = Duration::from_secs(60);

fn timeline(running: &[(u64, Option<Duration>)]) -> Timeline {
    Timeline {
        now: UnixTime::from_seconds(1_000),
        running: (running.iter())
            .map(|(holds, ends_in)| Running {
                holds: *holds * GIB,
                margin: 0,
                end: ends_in.map_or(End::Unknown, End::In),
            })
            .collect(),
        swap: 0,
    }
}

#[test]
fn a_build_is_booked_at_the_first_end_that_frees_what_it_needs() {
    let timeline = timeline(&[(4, Some(20 * MINUTE)), (6, Some(5 * MINUTE))]);

    assert_eq!(
        timeline.booking(8 * GIB, (3 * GIB).into()),
        Booking::At {
            after: 5 * MINUTE,
            spare: GIB - 1
        }
    );
    assert_eq!(
        timeline.booking(12 * GIB, (3 * GIB).into()),
        Booking::At {
            after: 20 * MINUTE,
            spare: GIB - 1
        }
    );
}

#[test]
fn a_build_too_big_for_the_machine_is_booked_once_every_build_ended() {
    let timeline = timeline(&[(4, Some(20 * MINUTE)), (6, Some(5 * MINUTE))]);

    assert_eq!(
        timeline.booking(40 * GIB, 0),
        Booking::At {
            after: 20 * MINUTE,
            spare: 0
        }
    );
}

#[test]
fn a_running_build_of_unknown_length_leaves_a_booking_past_it_unknown() {
    let timeline = timeline(&[(4, None), (6, Some(5 * MINUTE))]);

    assert!(matches!(
        timeline.booking(5 * GIB, 0),
        Booking::At { after, .. } if after == 5 * MINUTE
    ));
    assert_eq!(timeline.booking(8 * GIB, 0), Booking::Unknown);
    assert_eq!(Timeline::default().booking(GIB, 0), Booking::Unknown);
}

#[test]
fn a_run_past_its_predicted_end_counts_its_overrun_with_no_end_left() {
    let late = Running::of((GIB, 0), 10 * MINUTE, Some(8 * MINUTE));
    let due = Running::of((GIB, 0), 6 * MINUTE, Some(8 * MINUTE));
    let unknown = Running::of((GIB, 0), 6 * MINUTE, None);

    assert_eq!(late.end, End::Overran(2 * MINUTE));
    assert_eq!(late.ends_in(), None);
    assert_eq!(due.ends_in(), Some(2 * MINUTE));
    assert_eq!(unknown.end, End::Unknown);
}

#[test]
fn a_build_past_its_predicted_end_is_booked_to_run_as_long_again_as_it_overran() {
    let late = Running::of((8 * GIB, 0), 10 * MINUTE, Some(8 * MINUTE));
    let timeline = Timeline {
        running: vec![late],
        ..timeline(&[])
    };

    let booking = timeline.booking(6 * GIB, 0);

    assert!(
        matches!(booking, Booking::At { after, .. } if after == 2 * MINUTE),
        "{booking:?}"
    );
    assert_eq!(booking.passes(2 * GIB, Some(MINUTE)), Some(Pass::EndsFirst));
    assert_eq!(booking.passes(2 * GIB, Some(3 * MINUTE)), None);
}

#[test]
fn a_short_build_passes_the_booking_and_a_long_one_does_not() {
    let booking = Booking::At {
        after: 10 * MINUTE,
        spare: GIB,
    };

    assert_eq!(
        booking.passes(4 * GIB, Some(8 * MINUTE)),
        Some(Pass::EndsFirst)
    );
    assert_eq!(booking.passes(4 * GIB, Some(30 * MINUTE)), None);
    assert_eq!(booking.passes(4 * GIB, None), None, "its length is unknown");
}

#[test]
fn a_build_that_fits_beside_the_booking_passes_whatever_its_length() {
    let mut booking = Booking::At {
        after: 10 * MINUTE,
        spare: 3 * GIB,
    };

    let pass = booking.passes(2 * GIB, None);
    assert_eq!(pass, Some(Pass::Beside(2 * GIB)));
    booking.passed(Pass::Beside(2 * GIB));

    assert_eq!(
        booking.passes(2 * GIB, None),
        None,
        "1 GiB is left beside it"
    );
    assert_eq!(Booking::Unknown.passes(GIB, Some(MINUTE)), None);
}

#[test]
fn a_booking_leaves_the_booked_build_more_than_it_needs() {
    // A build that takes all 2 GiB of the rest would leave the booked one
    // exactly what it needs, which no start fits in.
    let timeline = timeline(&[(8, Some(5 * MINUTE))]);

    let booking = timeline.booking(10 * GIB, (4 * GIB).into());

    assert_eq!(booking.passes(2 * GIB, None), None);
    assert_eq!(
        booking.passes(2 * GIB - 1, None),
        Some(Pass::Beside(2 * GIB - 1))
    );
}

#[test]
fn a_build_s_end_takes_back_the_swap_that_held_its_margin() {
    // The end frees 8 GiB of RAM but takes back the 4 GiB of swap that held its
    // margin.
    let covered = |swap| Timeline {
        running: vec![Running {
            holds: 8 * GIB,
            margin: 4 * GIB,
            end: End::In(5 * MINUTE),
        }],
        swap,
        ..timeline(&[])
    };

    let spare = |booking: Booking| match booking {
        Booking::At { spare, .. } => spare,
        Booking::Unknown => 0,
    };
    assert_eq!(
        spare(covered(4 * GIB).booking(7 * GIB, (4 * GIB).into())),
        GIB - 1
    );
    assert_eq!(
        spare(covered(0).booking(7 * GIB, (4 * GIB).into())),
        5 * GIB - 1
    );
}

#[test]
fn a_run_paused_past_its_prediction_has_no_end_left() {
    assert_eq!(remaining(Some(8 * MINUTE), 10 * MINUTE), None);
    assert_eq!(remaining(Some(8 * MINUTE), 6 * MINUTE), Some(2 * MINUTE));
    assert_eq!(remaining(None, MINUTE), None);
}

#[test]
fn a_build_s_end_frees_only_what_it_holds_in_ram() {
    // The job's end frees 4 GiB of RAM, which leaves the 6 GiB build under 2
    // GiB beside it.
    let job = Activity::Job {
        age: MINUTE,
        cost: crate::capacity::JobCost::counted_at(8 * GIB),
        memory: Some(8 * GIB),
        outlasting: Some(4 * GIB),
    };
    let running = Running::job(&job, 2 * GIB).map(|run| Running {
        end: End::In(5 * MINUTE),
        ..run
    });
    let timeline = Timeline {
        running: running.into_iter().collect(),
        ..timeline(&[])
    };

    let booking = timeline.booking(6 * GIB, (4 * GIB).into());

    assert_eq!(booking.passes(3 * GIB, None), None);
    assert!(
        matches!(booking, Booking::At { spare, .. } if spare == 2 * GIB - 1),
        "{booking:?}"
    );
}

#[test]
fn builds_that_end_together_free_their_memory_together() {
    // At both ends, 8 + 8 + 5 - 4 GiB are free.
    let ending = |holds, margin| Running {
        holds,
        margin,
        end: End::In(5 * MINUTE),
    };
    let timeline = Timeline {
        running: vec![ending(8 * GIB, 0), ending(5 * GIB, 4 * GIB)],
        swap: 4 * GIB,
        ..timeline(&[])
    };

    let booking = timeline.booking(12 * GIB, (8 * GIB).into());

    assert_eq!(
        booking,
        Booking::At {
            after: 5 * MINUTE,
            spare: 5 * GIB - 1
        }
    );
    assert_eq!(booking.passes(6 * GIB, None), None);
}

#[test]
fn a_command_s_end_frees_only_what_it_holds_in_ram() {
    let run = RunningMeasured {
        id: "command".into(),
        repository: "repo".into(),
        space: None,
        running_for: MINUTE,
        active: MINUTE,
        runs_for: Some(5 * MINUTE),
        using: 8 * GIB,
        expected: 8 * GIB,
        margin: 0,
        swapped: 4 * GIB,
        cached: 0,
        pause: PauseState::Running,
        backfilled: false,
        by_hand: false,
        interruptions: Default::default(),
        rest: None,
    };

    let running = Running::command(&run);

    assert_eq!(running.map(|running| running.holds), Some(4 * GIB));
}

#[test]
fn a_command_s_end_frees_none_of_its_active_cache() {
    // Active page cache outlasts the command, and the 4 GiB free already counts
    // it.
    let run = RunningMeasured {
        id: "command".into(),
        repository: "repo".into(),
        space: None,
        running_for: MINUTE,
        active: MINUTE,
        runs_for: Some(5 * MINUTE),
        using: 8 * GIB,
        expected: 8 * GIB,
        margin: 0,
        swapped: 0,
        cached: 4 * GIB,
        pause: PauseState::Running,
        backfilled: false,
        by_hand: false,
        interruptions: Default::default(),
        rest: None,
    };
    let timeline = Timeline {
        running: Running::command(&run).into_iter().collect(),
        ..timeline(&[])
    };

    let booking = timeline.booking(6 * GIB, (4 * GIB).into());

    assert_eq!(booking.passes(3 * GIB, None), None);
    assert_eq!(
        booking,
        Booking::At {
            after: 4 * MINUTE,
            spare: 2 * GIB - 1
        }
    );
}

#[test]
fn a_job_whose_swap_nothing_reads_frees_only_what_it_has_yet_to_use() {
    // Outside a slice, as on macOS, what a job holds may be out of RAM.
    let job = Activity::Job {
        age: MINUTE,
        cost: crate::capacity::JobCost::counted_at(8 * GIB),
        memory: Some(6 * GIB),
        outlasting: None,
    };

    let running = Running::job(&job, 2 * GIB);

    assert_eq!(running.map(|running| running.holds), Some(2 * GIB));
}

fn bookings() -> impl proptest::strategy::Strategy<Value = (Timeline, u64, i128)> {
    use proptest::prelude::*;
    let minutes = || (0..6u32).prop_map(|minutes| MINUTE * minutes);
    let end = prop_oneof![
        minutes().prop_map(End::In),
        minutes().prop_map(End::Overran),
        Just(End::Unknown),
    ];
    let run = (0..8u64, 0..4u64, end).prop_map(|(holds, margin, end)| Running {
        holds: holds * GIB,
        margin: margin.min(holds) * GIB,
        end,
    });
    let running = proptest::collection::vec(run, 0..6);
    (running, 0..8u64, 1..20u64, -2..8i64).prop_map(|(running, swap, needed, free)| {
        let timeline = Timeline {
            running,
            swap: swap * GIB,
            ..timeline(&[])
        };
        (timeline, needed * GIB, i128::from(free) * i128::from(GIB))
    })
}

fn free_at(timeline: &Timeline, free: i128, at: Duration) -> i128 {
    let ended = |run: &Running| run.booked_end().is_some_and(|end| end <= at);
    let pool = |runs: &mut dyn Iterator<Item = &Running>| {
        i128::from(crate::capacity::pooled_margin(runs.map(|run| run.margin)))
    };
    let before = pool(&mut timeline.running.iter());
    let after = pool(&mut timeline.running.iter().filter(|run| !ended(run)));
    let cover = |pool: i128| pool.min(i128::from(timeline.swap));
    let freed: i128 = (timeline.running.iter())
        .filter(|run| ended(run))
        .map(|run| i128::from(run.holds - run.margin))
        .sum();
    free + freed + (before - after) - (cover(before) - cover(after))
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn a_booking_ignores_the_order_of_the_running_builds(
        (timeline, needed, free) in bookings(),
    ) {
        let mut reversed = timeline.clone();
        reversed.running.reverse();
        proptest::prop_assert_eq!(timeline.booking(needed, free), reversed.booking(needed, free));
    }

    #[test]
    fn a_booking_is_the_first_end_the_build_fits_after_whatever_passes_beside_it(
        (timeline, needed, free) in bookings(),
    ) {
        let Booking::At { after, spare } = timeline.booking(needed, free) else {
            return Ok(());
        };
        let fits = |at| free_at(&timeline, free, at) > i128::from(needed);
        let every_end_known = timeline.running.iter().all(|run| run.booked_end().is_some());
        if !(every_end_known && !fits(after)) {
            let left = free_at(&timeline, free, after) - i128::from(spare);
            proptest::prop_assert!(left > i128::from(needed), "{left} left for {needed}");
        }
        let earlier = (timeline.running.iter()).filter_map(Running::booked_end).filter(|end| *end < after);
        for end in earlier {
            proptest::prop_assert!(!fits(end), "fits at {end:?} before {after:?}");
        }
    }
}

/// The margins pool into 8.49 GiB, of which one end releases only 2.49 GiB.
#[test]
fn a_build_s_end_frees_only_what_its_margin_releases_of_the_pool() {
    let run = |ends_in| Running {
        holds: 10 * GIB,
        margin: 6 * GIB,
        end: End::In(ends_in),
    };
    let timeline = Timeline {
        running: vec![run(5 * MINUTE), run(60 * MINUTE)],
        ..timeline(&[])
    };
    let released = crate::capacity::pooled_margin([6 * GIB, 6 * GIB]) - 6 * GIB;

    let booking = timeline.booking(6 * GIB, 0);

    let first = 4 * GIB + released;
    assert!(first < 7 * GIB, "{first}");
    assert_eq!(
        booking,
        Booking::At {
            after: 5 * MINUTE,
            spare: first - 6 * GIB - 1
        }
    );
}
