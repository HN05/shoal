use proptest::prelude::*;
use shoal_core::test_support::properties::config;

use super::*;
use crate::transfer::MachineDestination;

fn phases() -> impl Strategy<Value = MovePhase> {
    prop_oneof![
        Just(MovePhase::Waiting),
        Just(MovePhase::Packing),
        Just(MovePhase::Delivering),
        Just(MovePhase::Settling),
        Just(MovePhase::Delivered),
    ]
}

fn events() -> impl Strategy<Value = Event> {
    prop_oneof![
        phases().prop_map(Event::Packed),
        Just(Event::ReadWhole),
        Just(Event::Delivered),
        Just(Event::Unread),
        Just(Event::ArrivalUnknown),
    ]
}

proptest! {
    #![proptest_config(config())]

    /// A step that repeats, as after its answer went missing, never moves
    /// the move on again.
    #[test]
    fn a_repeated_event_moves_a_move_no_further(phase in phases(), event in events()) {
        if let Next::Move(to) = decide(phase, &event) {
            prop_assert_ne!(decide(to, &event), Next::Move(phase));
            prop_assert!(!matches!(decide(to, &event), Next::Move(_)), "{to} takes {event:?} again");
        }
    }

    /// Nothing returns a delivered move to an earlier phase.
    #[test]
    fn a_delivered_move_stays_delivered(event in events()) {
        prop_assert!(!matches!(decide(MovePhase::Delivered, &event), Next::Move(_)));
    }
}

#[test]
fn a_package_written_for_a_file_is_delivered_and_one_for_a_machine_is_not_yet() {
    let file = MoveDestination::File { path: "/p".into() };
    let machine = MoveDestination::Machine(MachineDestination {
        machine: "laptop".into(),
        member: None,
        resume: true,
    });
    assert_eq!(packed(&file), MovePhase::Delivered);
    assert_eq!(packed(&machine), MovePhase::Delivering);
    assert_eq!(packed(&MoveDestination::Held), MovePhase::Packing);
}

#[test]
fn a_package_written_late_is_refused_once_the_move_moved_on() {
    let packed = Event::Packed(MovePhase::Delivering);
    assert_eq!(
        decide(MovePhase::Packing, &packed),
        Next::Move(MovePhase::Delivering)
    );
    assert_eq!(decide(MovePhase::Delivered, &packed), Next::Refuse);
    assert_eq!(decide(MovePhase::Delivered, &Event::Unread), Next::Refuse);
}

#[test]
fn an_unknown_arrival_settles_until_the_destination_has_the_package() {
    use MovePhase::{Delivered, Delivering, Settling};
    assert_eq!(
        decide(Delivering, &Event::ArrivalUnknown),
        Next::Move(Settling)
    );
    assert_eq!(decide(Settling, &Event::Delivered), Next::Move(Delivered));
    assert_eq!(decide(Settling, &Event::Unread), Next::Refuse);
}

#[test]
fn a_waiting_move_takes_no_event_of_a_move_under_way() {
    for event in [Event::ReadWhole, Event::Delivered, Event::Unread] {
        assert_eq!(
            decide(MovePhase::Waiting, &event),
            Next::Refuse,
            "{event:?}"
        );
    }
}

#[test]
fn a_held_package_waits_for_its_reader_only_until_its_time() {
    let now = UnixTime::from_seconds(100);
    let waits = |destination, until| waits_for_reader(destination, until, now);
    assert!(waits(
        &MoveDestination::Held,
        Some(UnixTime::from_seconds(101))
    ));
    assert!(!waits(&MoveDestination::Held, Some(now)));
    assert!(!waits(&MoveDestination::Held, None));
    let client = MoveDestination::Client { path: "/p".into() };
    assert!(waits(&client, Some(UnixTime::from_seconds(101))));
    let file = MoveDestination::File { path: "/p".into() };
    assert!(!waits(&file, Some(UnixTime::from_seconds(101))));
}
