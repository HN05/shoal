use std::sync::Arc;

use super::*;
use shoal_ids::space_ids::SpaceId;

use crate::{packages::tests::hub, time::UnixTime};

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
async fn coming_back_keeps_a_release_the_hub_never_confirmed_for_its_answer() {
    let root = tempfile::tempdir().unwrap();
    let hub: Arc<Hub> = hub(&root, "", &[]).await;
    unconfirmed(&hub, &["plan"]).await;
    hub.forget_handed_over().await;
    assert_eq!(state(&hub, "plan").await, Some(HandingState::Unconfirmed));
}
