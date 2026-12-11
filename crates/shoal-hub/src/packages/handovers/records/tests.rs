use super::*;
use crate::follow_ups::FollowUps;
use crate::test_support::with_machines;

fn member(id: &str) -> MemberId {
    MemberId::from(id.to_owned())
}

fn space(id: &str) -> SpaceId {
    SpaceId::from(id.to_owned())
}

/// The state the hand-over of `id` from the laptop stands in.
fn state(tx: &Write<'_>, id: &str) -> Option<HandoverState> {
    let recorded = of_space(&tx.state(), &member("laptop"), &space(id)).unwrap();
    recorded.map(|recorded| recorded.standing.state)
}

#[test]
fn a_hand_over_moves_through_its_recorded_states_until_its_copy_is_retired() {
    let mut db = with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let (laptop, plan) = (member("laptop"), space("plan"));
    let handover = Handover {
        to: Some(member("desk")),
        ..Handover::of(&plan)
    };
    let (placed, _) = place(&tx, (&laptop, &plan), handover).unwrap();
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Placed));
    let released = Event::Released { handover: placed };
    let _ = change(&tx, (&laptop, &plan), released).unwrap();
    let to = member("desk");
    let (_, moved) = change(&tx, (&laptop, &plan), Event::Continue { to }).unwrap();
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Continuing));
    assert_eq!(moved, FollowUps::handovers());
    // Each space of the machine has its own hand-over.
    let _ = change(&tx, (&laptop, &space("fix")), Event::Retired).unwrap();
    assert_eq!(of_member(&tx.state(), &laptop).unwrap().len(), 1);
    // A step that changes nothing wakes nothing.
    let (_, unchanged) = change(&tx, (&laptop, &plan), Event::Retired).unwrap();
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Continuing));
    assert_eq!(unchanged, FollowUps::default());
    let _ = change(&tx, (&laptop, &plan), Event::Continued { answered: true }).unwrap();
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Claimed));
    let _ = change(&tx, (&laptop, &plan), Event::Retired).unwrap();
    assert_eq!(state(&tx, "plan"), None);
}

#[test]
fn a_placement_its_machine_did_not_release_starts_again_in_its_place() {
    let mut db = with_machines(&["laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let (laptop, plan) = (member("laptop"), space("plan"));
    let kept = Handover::of(&plan);
    let _ = change(&tx, (&laptop, &plan), Event::Placed { handover: kept }).unwrap();
    let placed = Handover {
        to: Some(member("desk")),
        ..Handover::of(&plan)
    };
    let _ = change(&tx, (&laptop, &plan), Event::Placed { handover: placed }).unwrap();
    let recorded = of_space(&tx.state(), &laptop, &plan).unwrap().unwrap();
    assert_eq!(recorded.standing.state, HandoverState::Placed);
    assert_eq!(recorded.standing.handover.to, Some(member("desk")));
}

#[test]
fn a_placement_on_the_hub_chooses_no_machine() {
    let handover = Handover::placed(&space("talk"), &Destination::Hub);
    assert_eq!(handover.to, None);
}
