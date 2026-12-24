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
    tallies.started(&booked, Duration::from_secs(60));
    tallies.started(&behind, Duration::from_secs(10));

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
