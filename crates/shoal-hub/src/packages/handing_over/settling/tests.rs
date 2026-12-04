use std::sync::Arc;

use super::*;
use crate::{packages::tests::hub, stand_in::StandIn, time::UnixTime};

/// Record the hand-over of each of `ids` released without the hub's answer.
async fn unconfirmed(hub: &Hub, ids: &[&str]) {
    let ids: Vec<SpaceId> = ids
        .iter()
        .map(|id| SpaceId::from((*id).to_owned()))
        .collect();
    (hub.store)
        .write(move |tx| {
            for id in &ids {
                shoal_store::test_support::seeds::bare_space(tx, id)?;
                let at = UnixTime::from_seconds(1);
                for event in [Event::Begin { at }, Event::Delivered, Event::Releasing] {
                    records::change(tx, id, event)?;
                }
            }
            Ok(())
        })
        .await
        .unwrap();
}

async fn state(hub: &Hub, id: &str) -> Option<HandingState> {
    let id = SpaceId::from(id.to_owned());
    hub.store
        .read(move |tx| records::state(tx, &id))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_release_the_hub_never_confirmed_ends_as_the_hub_answers_and_resumes_what_stays() {
    let root = tempfile::tempdir().unwrap();
    let hub: Arc<Hub> = hub(&root, "", &[]).await;
    unconfirmed(&hub, &["fix", "plan"]).await;
    let daemon = StandIn::default().without_spaces();
    let asked = std::sync::Mutex::new(None);
    let ask = async |call| {
        *asked.lock().unwrap() = Some(call);
        Ok(Reply::Unchosen(vec![SpaceId::from("plan".to_owned())]))
    };
    hub.settle_unconfirmed(&daemon, ask).await;
    let Some(Call::Unconfirmed { mut spaces }) = asked.into_inner().unwrap() else {
        panic!("the machine asked the hub nothing about its releases");
    };
    spaces.sort();
    assert_eq!(
        spaces,
        ["fix", "plan"].map(|id| SpaceId::from(id.to_owned()))
    );
    assert_eq!(state(&hub, "fix").await, None);
    assert_eq!(state(&hub, "plan").await, None);
    assert_eq!(daemon.resumed(), [SpaceId::from("plan".to_owned())]);
}

#[tokio::test]
async fn coming_back_keeps_a_release_the_hub_never_confirmed_for_its_answer() {
    let root = tempfile::tempdir().unwrap();
    let hub: Arc<Hub> = hub(&root, "", &[]).await;
    unconfirmed(&hub, &["plan"]).await;
    hub.forget_handed_over().await;
    assert_eq!(state(&hub, "plan").await, Some(HandingState::Unconfirmed));
}

#[tokio::test]
async fn a_settlement_holds_each_release_so_another_asks_nothing_of_it_meanwhile() {
    let root = tempfile::tempdir().unwrap();
    let hub: Arc<Hub> = hub(&root, "", &[]).await;
    unconfirmed(&hub, &["plan"]).await;
    let held = hub.claim_unconfirmed().await.unwrap();
    let held_spaces: Vec<&SpaceId> = held.iter().map(|(space, _)| space).collect();
    assert_eq!(held_spaces, [&SpaceId::from("plan".to_owned())]);
    // Another settlement, as one link's opening beside a stay makes.
    let asked = std::sync::Mutex::new(None);
    let ask = async |call| {
        *asked.lock().unwrap() = Some(call);
        Ok(Reply::Unchosen(Vec::new()))
    };
    let daemon = StandIn::default().without_spaces();
    hub.settle_unconfirmed(&daemon, ask).await;
    assert!(asked.into_inner().unwrap().is_none());
    assert_eq!(state(&hub, "plan").await, Some(HandingState::Unconfirmed));
}
