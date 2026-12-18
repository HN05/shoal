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
                ends_in: *ends_in,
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
fn a_run_past_its_predicted_end_ends_at_an_unknown_time() {
    let late = Running::of((GIB, 0), 10 * MINUTE, Some(8 * MINUTE));
    let due = Running::of((GIB, 0), 6 * MINUTE, Some(8 * MINUTE));

    assert_eq!(late.ends_in, None);
    assert_eq!(due.ends_in, Some(2 * MINUTE));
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
    // 4 GiB free and 8 GiB at the end leave 12 GiB for a 10 GiB build:
    // a build that takes all 2 GiB of the rest would leave it exactly what
    // it needs, which no start fits in.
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
    // The 8 GiB build's 4 GiB margin sits in swap, which the 4 GiB free
    // now counts: its end frees 8 GiB of RAM but takes that 4 GiB back.
    let covered = |swap| Timeline {
        running: vec![Running {
            holds: 8 * GIB,
            margin: 4 * GIB,
            ends_in: Some(5 * MINUTE),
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
    // An 8 GiB job holds 4 GiB of it in swap: its end frees 4 GiB of RAM,
    // so beside 4 GiB free it leaves a 6 GiB build under 2 GiB, too little
    // for a 3 GiB build that runs past the booking.
    let job = Activity::Job {
        age: MINUTE,
        cost: crate::capacity::JobCost::counted_at(8 * GIB),
        memory: Some(8 * GIB),
        outlasting: Some(4 * GIB),
    };
    let running = Running::job(&job, 2 * GIB).map(|run| Running {
        ends_in: Some(5 * MINUTE),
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
    // Two builds end at once: one frees 8 GiB, the other 5 GiB but takes
    // back the 4 GiB of swap that held its margin. Beside 8 GiB free, a
    // 12 GiB build has 17 GiB then, not the 16 GiB the first end alone
    // would show, nor the 21 GiB both ends would without the swap.
    let ending = |holds, margin| Running {
        holds,
        margin,
        ends_in: Some(5 * MINUTE),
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
    // A command reports what of what it holds its reading does not show
    // in RAM: its scope's swap, or all of it where its process tree's sum
    // reads it.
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
    // Half of an 8 GiB command is active page cache, which outlasts it and
    // which the 4 GiB free already counts: its end leaves 8 GiB, so a
    // 6 GiB build booked there has under 2 GiB beside it, too little for
    // a 3 GiB build that runs past the booking.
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

/// A machine's free memory, a waiting build's need and the running builds,
/// in GiB and minutes small enough that ends often fall together.
fn bookings() -> impl proptest::strategy::Strategy<Value = (Timeline, u64, i128)> {
    use proptest::prelude::*;
    let run =
        (0..8u64, 0..4u64, proptest::option::of(0..6u64)).prop_map(|(holds, margin, ends_in)| {
            Running {
                holds: holds * GIB,
                margin: margin.min(holds) * GIB,
                ends_in: ends_in.map(|minutes| MINUTE * minutes as u32),
            }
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

/// What is free once every build predicted to end by `at` has, recounted
/// from scratch: what they hold beside their margins, what their margins
/// release of the running builds' pooled margins, less the swap cover
/// that pool loses.
fn free_at(timeline: &Timeline, free: i128, at: Duration) -> i128 {
    let ended = |run: &Running| run.ends_in.is_some_and(|ends_in| ends_in <= at);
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

    /// The order the running builds come in changes no booking.
    #[test]
    fn a_booking_ignores_the_order_of_the_running_builds(
        (timeline, needed, free) in bookings(),
    ) {
        let mut reversed = timeline.clone();
        reversed.running.reverse();
        proptest::prop_assert_eq!(timeline.booking(needed, free), reversed.booking(needed, free));
    }

    /// A booked build fits at its booking, with more than it needs left
    /// once a build beside it takes all the spare, and fits at no earlier
    /// end.
    #[test]
    fn a_booking_is_the_first_end_the_build_fits_after_whatever_passes_beside_it(
        (timeline, needed, free) in bookings(),
    ) {
        let Booking::At { after, spare } = timeline.booking(needed, free) else {
            return Ok(());
        };
        let fits = |at| free_at(&timeline, free, at) > i128::from(needed);
        let every_end_known = timeline.running.iter().all(|run| run.ends_in.is_some());
        if !(every_end_known && !fits(after)) {
            let left = free_at(&timeline, free, after) - i128::from(spare);
            proptest::prop_assert!(left > i128::from(needed), "{left} left for {needed}");
        }
        let earlier = (timeline.running.iter()).filter_map(|run| run.ends_in).filter(|end| *end < after);
        for end in earlier {
            proptest::prop_assert!(!fits(end), "fits at {end:?} before {after:?}");
        }
    }
}

/// Two builds' 6 GiB margins pool into 8.49 GiB, so the end of one
/// releases only the 2.49 GiB the other leaves of that, beside the 4 GiB
/// it holds of its median.
#[test]
fn a_build_s_end_frees_only_what_its_margin_releases_of_the_pool() {
    let run = |ends_in| Running {
        holds: 10 * GIB,
        margin: 6 * GIB,
        ends_in: Some(ends_in),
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
