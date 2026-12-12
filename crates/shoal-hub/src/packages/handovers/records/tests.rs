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

/// The pool's task of `id`, handed over by the laptop.
fn handed_task(id: &str) -> shoal_protocol::hub::pool::PooledTask {
    let task = shoal_protocol::test_support::pooled_task(id, 4, "laptop", (None, 10));
    shoal_protocol::hub::pool::PooledTask {
        work: shoal_protocol::hub::pool::PooledWork::Handover {
            from: member("laptop"),
            rank: shoal_protocol::rank::CarriedRank {
                priority: None,
                tier: shoal_protocol::rank::Tier::Started,
                created_at: crate::time::UnixTime::from_seconds(1),
            },
        },
        ..task
    }
}

/// A space taken over through the pool waits there until a machine wins
/// it, whose grant continues it there, and its task leaves the pool once
/// that machine has it.
#[test]
fn a_won_task_continues_its_space_and_leaves_the_pool_once_claimed() {
    let mut db = with_machines(&["laptop", "desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let (laptop, plan) = (member("laptop"), space("plan"));
    let _ = change(&tx, (&laptop, &plan), Event::TakenOver).unwrap();
    let now = crate::time::UnixTime::from_seconds(20);
    crate::pool::keep_handover(&tx, &handed_task("plan"), now).unwrap();
    let (continues, _) = continue_won(&tx, (&laptop, &plan), &member("desk")).unwrap();
    assert!(continues);
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Continuing));
    assert!(
        crate::pool::pooled(&tx.state(), &plan),
        "the task left the pool before the import"
    );
    let continued = Event::Continued { answered: true };
    let (_, follow_ups) = change(&tx, (&laptop, &plan), continued).unwrap();
    assert_eq!(state(&tx, "plan"), Some(HandoverState::Claimed));
    assert!(!crate::pool::pooled(&tx.state(), &plan));
    assert_eq!(follow_ups, FollowUps::handovers().and(FollowUps::pool()));
}

/// A task whose space no longer waits for a machine leaves the pool as a
/// machine wins it, which then continues nothing.
#[test]
fn a_task_won_after_its_machine_came_back_leaves_the_pool() {
    let mut db = with_machines(&["laptop", "desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let (laptop, plan) = (member("laptop"), space("plan"));
    let now = crate::time::UnixTime::from_seconds(20);
    crate::pool::keep_handover(&tx, &handed_task("plan"), now).unwrap();
    let (continues, follow_ups) = continue_won(&tx, (&laptop, &plan), &member("desk")).unwrap();
    assert!(!continues);
    assert!(!crate::pool::pooled(&tx.state(), &plan));
    assert_eq!(follow_ups, FollowUps::pool());
}
