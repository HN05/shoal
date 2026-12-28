use std::time::Duration;

use super::*;

#[test]
fn bookings_count_booked_waits_and_time_held_behind_them() {
    let start = UnixTime::from_seconds(1_000);
    let mut tallies = Tallies::new(start);
    let booked = QueueEntryId::from("booked".to_owned());
    let behind = QueueEntryId::from("behind".to_owned());
    let step = (start, Duration::from_secs(5));
    let booking = HeldBy::Booked {
        needed: 1,
        left: 0,
        at: None,
        whole_machine: false,
    };
    let unknown = HeldBy::BehindBooking {
        booked: None,
        ends: None,
    };
    tallies.held_by(&booked, &booking, step, false);
    tallies.held_by(&behind, &unknown, step, true);
    tallies.held_by(&behind, &unknown, step, false);
    tallies.started(&booked, start, Duration::from_secs(60));
    tallies.started(&behind, start, Duration::from_secs(10));

    let bookings = tallies.report(start, Left::default()).bookings;
    assert_eq!(bookings.booked.map(|booked| booked.max), Some(60));
    assert_eq!(
        bookings.behind.get(&Behind::Unknown),
        Some(&HeldBehind {
            seconds: 10,
            with_room: 5
        })
    );
}

#[test]
fn a_slip_counts_from_the_first_start_a_pass_named() {
    let start = UnixTime::from_seconds(1_000);
    let at = |seconds| start + Duration::from_secs(seconds);
    let mut tallies = Tallies::new(start);
    let mut run = |id: &str, booked: &[Option<u64>], started| {
        let id = QueueEntryId::from(id.to_owned());
        for booked in booked {
            let held = HeldBy::Booked {
                needed: 1,
                left: 0,
                at: booked.map(at),
                whole_machine: false,
            };
            tallies.held_by(&id, &held, (start, Duration::from_secs(5)), false);
        }
        tallies.started(&id, at(started), Duration::from_secs(started));
    };
    run("late", &[None, Some(100), Some(200)], 230);
    run("early", &[Some(100)], 40);
    run("never named", &[None], 500);

    let slips = tallies.report(start, Left::default()).bookings.slips;
    let slips = slips.expect("booked work started");
    assert_eq!((slips.by.count, slips.by.max, slips.late), (2, 130, 1));
}

#[test]
fn a_build_is_overtaken_by_each_later_peer_that_starts_first() {
    let start = UnixTime::from_seconds(1_000);
    let mut tallies = Tallies::new(start);
    let id = |id: &str| QueueEntryId::from(id.to_owned());
    let at = |seconds| start + Duration::from_secs(seconds);
    tallies.build_started(&id("second"), at(0), [id("first")]);
    tallies.build_started(&id("third"), at(5), [id("first")]);
    for _ in 0..2 {
        tallies.held_up(&id("first"), vec![id("third")], Duration::from_secs(5));
    }
    tallies.build_started(&id("first"), at(15), []);

    let bookings = tallies.report(start, Left::default()).bookings;
    let overtaken = bookings.overtaken.expect("builds started");
    assert_eq!((overtaken.count, overtaken.p50, overtaken.max), (3, 0, 2));
    let held_up = bookings.held_up.expect("one was held up");
    let seconds = held_up.seconds;
    assert_eq!((held_up.by, seconds.count, seconds.max), (1, 1, 10));
}

#[test]
fn builds_that_start_together_overtake_none_of_each_other() {
    let start = UnixTime::from_seconds(1_000);
    let mut tallies = Tallies::new(start);
    let id = |id: &str| QueueEntryId::from(id.to_owned());
    tallies.build_started(&id("later"), start, [id("first")]);
    tallies.build_started(&id("first"), start, []);

    let bookings = tallies.report(start, Left::default()).bookings;
    assert_eq!(bookings.overtaken.expect("builds started").max, 0);
}
