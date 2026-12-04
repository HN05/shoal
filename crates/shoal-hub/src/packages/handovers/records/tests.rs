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
    let _ = change(&tx, (&laptop, &plan), Event::Placed { handover }).unwrap();
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Placed));
    let released = Event::Released { workspace: None };
    let _ = change(&tx, (&laptop, &plan), released).unwrap();
    let to = member("desk");
    let (_, moved) = change(&tx, (&laptop, &plan), Event::Continue { to }).unwrap();
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Continuing));
    assert_eq!(moved, FollowUps::handovers());
    // Each space of the machine has its own hand-over.
    let _ = change(&tx, (&laptop, &space("fix")), Event::Retired).unwrap();
    assert_eq!(of_member(&tx, &laptop).unwrap().len(), 1);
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
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let (laptop, plan) = (member("laptop"), space("plan"));
    let kept = Handover::of(&plan);
    let _ = change(&tx, (&laptop, &plan), Event::Placed { handover: kept }).unwrap();
    let placed = Handover {
        to: Some(member("desk")),
        ..Handover::of(&plan)
    };
    let _ = change(&tx, (&laptop, &plan), Event::Placed { handover: placed }).unwrap();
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

/// Record the laptop's hand-over of `space`, placed on the desk, following
/// the workspace `within`, and released.
fn released(tx: &Write<'_>, space: &SpaceId, within: Option<&SpaceId>) {
    let laptop = member("laptop");
    let handover = Handover {
        to: Some(member("desk")),
        within: within.cloned(),
        ..Handover::of(space)
    };
    let _ = change(tx, (&laptop, space), Event::Placed { handover }).unwrap();
    let released = Event::Released { workspace: None };
    let _ = change(tx, (&laptop, space), released).unwrap();
}

#[test]
fn the_chats_in_a_workspace_s_worktree_go_where_it_went_in_the_write_that_claims_it() {
    let mut db = with_machines(&["laptop"]);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let (laptop, fix, talk) = (member("laptop"), space("fix"), space("talk"));
    released(&tx, &fix, None);
    released(&tx, &talk, Some(&fix));
    let _ = change(&tx, (&laptop, &fix), Event::Continue { to: member("desk") }).unwrap();
    assert_eq!(state(&tx, "talk"), Some(HandoverState::Released));
    let _ = change(&tx, (&laptop, &fix), Event::Continued { answered: true }).unwrap();
    assert_eq!(state(&tx, "fix"), Some(HandoverState::Claimed));
    assert_eq!(state(&tx, "talk"), Some(HandoverState::Continuing));
}

#[test]
fn the_chats_in_a_workspace_s_worktree_stay_once_it_stayed() {
    let mut db = with_machines(&["laptop"]);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let (laptop, fix, talk) = (member("laptop"), space("fix"), space("talk"));
    released(&tx, &fix, None);
    released(&tx, &talk, Some(&fix));
    let _ = change(&tx, (&laptop, &fix), Event::Continue { to: member("desk") }).unwrap();
    let _ = change(&tx, (&laptop, &fix), Event::Continued { answered: false }).unwrap();
    assert_eq!(state(&tx, "fix"), None);
    assert_eq!(state(&tx, "talk"), None);
}

#[test]
fn a_chat_released_once_its_workspace_went_follows_it_at_once() {
    let mut db = with_machines(&["laptop"]);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    let (laptop, fix, talk) = (member("laptop"), space("fix"), space("talk"));
    released(&tx, &fix, None);
    let _ = change(&tx, (&laptop, &fix), Event::Continue { to: member("desk") }).unwrap();
    let _ = change(&tx, (&laptop, &fix), Event::Continued { answered: true }).unwrap();
    released(&tx, &talk, Some(&fix));
    let _ = follow_workspace(&tx, &laptop, &talk).unwrap();
    assert_eq!(state(&tx, "talk"), Some(HandoverState::Continuing));
}
