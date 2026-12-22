use anyhow::Result;
use shoal_daemon_base::alerts::{Kept, unread_of};
use shoal_store::{State, test_support};

use super::super::store::withdraw;
use super::super::tests::{owners, pending_port};
use super::*;

fn store() -> Result<rusqlite::Connection> {
    test_support::migrated_with(crate::migrations::TESTED)
}

fn space(name: &str) -> SpaceId {
    SpaceId::from(name)
}

fn stored(tx: &Write<'_>, request: &ApprovalRequest) -> ApprovalRequest {
    by_key(&tx.read(), &request.key).unwrap().unwrap()
}

fn users_notices_of(state: &State, request: &ApprovalRequest) -> usize {
    let about = |kept: &Kept| kept.subject() == Some(request.key.as_str());
    unread_of(state, None).iter().filter(|kept| about(kept)).count()
}

fn user_alerted() -> FollowUps {
    Alerted {
        user: true,
        ..Alerted::default()
    }
    .into()
}

/// Record `request` as routed to `decider`, as a routing would.
fn held_by(tx: &Write<'_>, request: &ApprovalRequest, decider: &SpaceId) -> Result<()> {
    let held = ApprovalRequest {
        decider: Some(decider.clone()),
        routed: true,
        ..stored(tx, request)
    };
    row::write(tx, &held)
}

#[test]
fn a_refusal_from_elsewhere_gives_back_only_a_request_still_waiting_there() -> Result<()> {
    let mut db = store()?;
    let tx = test_support::write(&mut db)?;
    owners(&tx)?;
    let far = space("far");
    let waiting = pending_port(&tx, "waiting")?;
    held_by(&tx, &waiting, &far)?;
    assert_eq!(hand_back(&tx, &waiting.key, Some(&far))?, user_alerted());
    assert_eq!(stored(&tx, &waiting).decider, None);
    assert_eq!(users_notices_of(&tx.state(), &waiting), 1);
    let withdrawn = pending_port(&tx, "withdrawn")?;
    held_by(&tx, &withdrawn, &far)?;
    withdraw(&tx, &withdrawn)?;
    let unchanged = hand_back(&tx, &withdrawn.key, Some(&far))?;
    assert_eq!(unchanged, FollowUps::default());
    assert_eq!(stored(&tx, &withdrawn).status, DecisionStatus::Withdrawn);
    let passed = pending_port(&tx, "passed")?;
    held_by(&tx, &passed, &space("other"))?;
    let unchanged = hand_back(&tx, &passed.key, Some(&far))?;
    assert_eq!(unchanged, FollowUps::default());
    assert_eq!(stored(&tx, &passed).decider, Some(space("other")));
    let notified = [&withdrawn, &passed].map(|request| users_notices_of(&tx.state(), request));
    assert_eq!(notified, [0, 0]);
    Ok(())
}
