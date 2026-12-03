use super::*;
use crate::test_support::with_machines;

fn member(id: &str) -> MemberId {
    MemberId::from(id.to_owned())
}

fn space(id: &str) -> SpaceId {
    SpaceId::from(id.to_owned())
}

/// The state the hand-over of `id` from the laptop stands in.
fn state(tx: &Connection, id: &str) -> Option<HandoverState> {
    let recorded = of_space(tx, &member("laptop"), &space(id)).unwrap();
    recorded.map(|recorded| recorded.standing.state)
}

#[test]
fn a_hand_over_moves_through_its_recorded_states_until_its_copy_is_retired() {
    let mut db = with_machines(&["laptop"]);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let (laptop, plan) = (member("laptop"), space("plan"));
    let handover = Handover {
        to: Some(member("desk")),
        ..Handover::of(&plan)
    };
    change(&tx, (&laptop, &plan), Event::Placed { handover }).unwrap();
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Placed));
    let released = Event::Released { workspace: None };
    change(&tx, (&laptop, &plan), released).unwrap();
    let to = member("desk");
    change(&tx, (&laptop, &plan), Event::Continue { to }).unwrap();
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Continuing));
    // Each space of the machine has its own hand-over.
    change(&tx, (&laptop, &space("fix")), Event::Retired).unwrap();
    assert_eq!(of_member(&tx, &laptop).unwrap().len(), 1);
    change(&tx, (&laptop, &plan), Event::Retired).unwrap();
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Continuing));
    let claimed = Event::Continued {
        answered: true,
        claimed: true,
    };
    change(&tx, (&laptop, &plan), claimed).unwrap();
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Claimed));
    change(&tx, (&laptop, &plan), Event::Retired).unwrap();
    assert_eq!(state(&tx, "plan"), None);
}

#[test]
fn a_placement_its_machine_did_not_release_starts_again_in_its_place() {
    let mut db = with_machines(&["laptop"]);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let (laptop, plan) = (member("laptop"), space("plan"));
    let kept = Handover::of(&plan);
    change(&tx, (&laptop, &plan), Event::Placed { handover: kept }).unwrap();
    let placed = Handover {
        to: Some(member("desk")),
        ..Handover::of(&plan)
    };
    change(&tx, (&laptop, &plan), Event::Placed { handover: placed }).unwrap();
    let recorded = of_space(&tx, &laptop, &plan).unwrap().unwrap();
    assert_eq!(recorded.standing.state, HandoverState::Placed);
    assert_eq!(recorded.standing.handover.to, Some(member("desk")));
}

#[test]
fn a_destination_reads_back_as_the_hub_wrote_it() {
    let destination = Destination::Hub;
    let handover = Handover::placed(&space("talk"), Some(&space("fix")), &destination).unwrap();
    assert_eq!(handover.to, None);
    assert_eq!(handover.within, Some(space("fix")));
    assert_eq!(handover.destination().unwrap(), Some(Destination::Hub));
}
