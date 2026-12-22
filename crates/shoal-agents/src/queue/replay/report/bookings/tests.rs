use std::time::Duration;

use super::*;

#[test]
fn behind_names_the_booking_a_hold_waits_for() {
    let now = UnixTime::from_seconds(1_000);
    let behind =
        |booked: Option<UnixTime>| Behind::of(&HeldBy::BehindBooking { booked, ends: None }, now);
    assert_eq!(behind(None), Some(Behind::Unknown));
    assert_eq!(behind(Some(now)), Some(Behind::Now));
    assert_eq!(
        behind(Some(now + Duration::from_secs(60))),
        Some(Behind::Later)
    );
    assert_eq!(Behind::of(&HeldBy::BehindBuild, now), Some(Behind::Build));
    assert_eq!(Behind::of(&HeldBy::MaxJobs, now), None);
}
