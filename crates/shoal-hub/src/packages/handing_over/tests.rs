use anyhow::anyhow;
use shoal_protocol::hub::placement::Decision;
use shoal_schedule::placement::{Policy, Reason};

use super::*;

fn desk() -> Destination {
    Destination::Machine(Decision {
        machine: "desk".into(),
        name: "desk".into(),
        reason: Reason::NoHeavyAgents,
        policy: Policy::Balanced,
        unanswered: None,
        skipped: Vec::new(),
        agent: None,
        waits: false,
    })
}

#[test]
fn a_release_the_hub_may_have_taken_leaves_the_space_and_one_it_surely_did_not_keeps_it() {
    let went = |released| matches!(released_as(released, desk()), Handed::Went(_));
    let unsure = |released| matches!(released_as(released, desk()), Handed::Unconfirmed(_));
    let stays = |released| matches!(released_as(released, desk()), Handed::Stayed(_));
    assert!(went(Some(Ok(Reply::Delivered))));
    // Its answer never came, in time or at all.
    assert!(unsure(None));
    assert!(unsure(Some(Err(Unanswered("no answer".into()).into()))));
    // It refused the release, as with no placement waiting.
    assert!(stays(Some(Err(anyhow!("no hand-over waits")))));
}

/// A hub with the space `plan`, whose final package reached the hub.
async fn placing(root: &tempfile::TempDir) -> (Arc<Hub>, SpaceId) {
    let hub = crate::packages::tests::hub(root, "", &[]).await;
    let plan = SpaceId::from("plan".to_owned());
    let id = plan.clone();
    (hub.store)
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &id)?;
            let at = UnixTime::from_seconds(1);
            for event in [Event::Begin { at }, Event::Delivered] {
                records::change(tx, &id, event)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    (hub, plan)
}

async fn state(hub: &Hub, id: &SpaceId) -> Option<records::HandingState> {
    let id = id.clone();
    hub.store
        .read(move |tx| records::state(tx, &id))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_space_leaves_its_restores_before_its_release_is_recorded() {
    let root = tempfile::tempdir().unwrap();
    let (hub, plan) = placing(&root).await;
    let daemon = crate::stand_in::StandIn::default();
    let _releasing = hub.leave_space(&daemon, &plan).await.unwrap();
    assert_eq!(daemon.cancelled(), std::slice::from_ref(&plan));
    assert_eq!(
        state(&hub, &plan).await,
        Some(records::HandingState::Unconfirmed)
    );
    // A release the hub refused gets back what the space saved.
    hub.stays_after_leaving(&daemon, &plan).await;
    assert_eq!(daemon.resumed(), std::slice::from_ref(&plan));
    assert_eq!(
        state(&hub, &plan).await,
        Some(records::HandingState::Stayed)
    );
}

#[tokio::test]
async fn a_release_is_asked_about_only_once_no_claim_carries_its_hand_over_on() {
    let root = tempfile::tempdir().unwrap();
    let (hub, plan) = placing(&root).await;
    let unconfirmed = || hub.store.read(|db| records::unconfirmed(db));
    let daemon = crate::stand_in::StandIn::default();
    let releasing = hub.leave_space(&daemon, &plan).await.unwrap();
    // Its word may still be on its way, which the hub's answer settles.
    assert!(unconfirmed().await.unwrap().is_empty());
    leaving::end_release(releasing, &plan).await;
    // As once that answer did not come, or after a crash.
    assert_eq!(unconfirmed().await.unwrap(), [plan]);
}
