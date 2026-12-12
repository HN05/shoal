use super::{follow_ups, may_reach_elsewhere, told_coordinator, told_parties};
use crate::follow_ups::FollowUp;
use crate::model::{Reparented, SpaceRef};
use shoal_ids::space_ids::SpaceId;
use shoal_store::tree::Receiver;

fn named(name: &str) -> SpaceRef {
    SpaceRef {
        id: SpaceId::from(name),
        name: name.into(),
        worktree: None,
    }
}

fn moved(changed: bool) -> Reparented {
    Reparented {
        space: named("child"),
        from: named("lead"),
        to: SpaceRef::root(),
        changed,
    }
}

#[test]
fn a_move_passes_on_requests_and_tells_the_agent_and_coordinators() {
    let follow_ups = follow_ups(&moved(true), SpaceId::from("lead"));

    let calls = follow_ups.calls();
    assert!(
        matches!(calls, [FollowUp::PassOnMoved(id), FollowUp::TellAgent(..), FollowUp::TellCoordinatorsOfMove(..)] if id.as_str() == "child"),
        "{calls:?}"
    );
}

#[test]
fn a_space_that_stays_where_it_was_tells_nobody() {
    let follow_ups = follow_ups(&moved(false), SpaceId::root());

    assert!(follow_ups.calls().is_empty(), "{:?}", follow_ups.calls());
}

#[test]
fn each_coordinator_hears_once_but_the_party_that_moved_it() {
    let (lead, user) = (SpaceId::from("lead"), SpaceId::root());
    let elsewhere = Receiver::Elsewhere(SpaceId::from("far"));
    let parties = vec![
        Receiver::Here(lead.clone()),
        Receiver::Here(user.clone()),
        Receiver::Here(user.clone()),
        elsewhere.clone(),
    ];

    let told = told_parties(parties, &lead);

    assert_eq!(told, [Receiver::Here(user), elsewhere]);
}

#[test]
fn the_notice_names_both_places() {
    let text = told_coordinator(&moved(true));

    assert!(text.contains("from below lead to the top level"), "{text}");
}

#[test]
fn only_a_move_with_nothing_below_it_elsewhere_stays_on_this_machine() {
    assert!(!may_reach_elsewhere(&Ok(false)));
    assert!(may_reach_elsewhere(&Ok(true)));
    assert!(may_reach_elsewhere(&Err(anyhow::anyhow!(
        "hub unreachable"
    ))));
}
