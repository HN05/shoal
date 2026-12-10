use super::*;

const GIB: u64 = 1 << 30;
const MINUTE: Duration = Duration::from_secs(60);

fn timeline(running: &[(u64, Option<Duration>)]) -> Timeline {
    Timeline {
        now: UnixTime::from_seconds(1_000),
        running: (running.iter())
            .map(|(holds, ends_in)| Running {
                holds: *holds * GIB,
                ends_in: *ends_in,
            })
            .collect(),
    }
}

#[test]
fn a_build_is_booked_at_the_first_end_that_frees_what_it_needs() {
    let timeline = timeline(&[(4, Some(20 * MINUTE)), (6, Some(5 * MINUTE))]);

    assert_eq!(
        timeline.booking(8 * GIB, (3 * GIB).into()),
        Booking::At {
            after: 5 * MINUTE,
            spare: GIB
        }
    );
    assert_eq!(
        timeline.booking(12 * GIB, (3 * GIB).into()),
        Booking::At {
            after: 20 * MINUTE,
            spare: GIB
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
    let late = Running::of(GIB, 10 * MINUTE, Some(8 * MINUTE));
    let due = Running::of(GIB, 6 * MINUTE, Some(8 * MINUTE));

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
