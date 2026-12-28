use std::sync::Arc;

use shoal_core::test_support::stalls::guard;
use shoal_ids::space_ids::SpaceId;
use shoal_store::test_support::unsynced_store_with;

use super::{Claims, HandoverHold};
use crate::signals::Signals;

async fn claims() -> (tempfile::TempDir, Claims) {
    let dir = tempfile::tempdir().unwrap();
    let store = unsynced_store_with(dir.path().join("state.sqlite"), crate::migrations::TESTED)
        .await
        .unwrap();
    (dir, Claims::new(store, Arc::new(Signals::default())))
}

fn id(name: &str) -> SpaceId {
    SpaceId::from(name)
}

#[tokio::test]
async fn a_hand_over_waits_only_for_its_own_spaces() {
    let (_dir, claims) = claims().await;
    let (a, b, c) = (id("a"), id("b"), id("c"));
    let held = claims.handovers([&a, &b]).await.unwrap();
    let waiting = claims.handovers([&b, &c]);
    tokio::pin!(waiting);

    tokio::select! {
        _ = &mut waiting => panic!("claimed a hand-over another holds"),
        () = guard("a refused claim", claims.refused.notified()) => {}
    }
    // The waiting claim holds none of its spaces meanwhile.
    let other = claims.try_handovers([&c]).await.unwrap().unwrap();
    other.release().await.unwrap();
    held.release().await.unwrap();

    waiting.await.unwrap().release().await.unwrap();
}

#[tokio::test]
async fn a_stop_within_the_hand_overs_that_cover_its_space_claims_nothing() {
    let (_dir, claims) = claims().await;
    let (a, b) = (id("a"), id("b"));
    let held = claims.handovers([&a, &b]).await.unwrap();
    let within = HandoverHold::Within(held.authority());

    assert!(claims.handover_within(&b, within).await.unwrap().is_none());
}

#[tokio::test]
async fn a_stop_within_other_hand_overs_never_waits_for_its_own() {
    let (_dir, claims) = claims().await;
    let (a, b) = (id("a"), id("b"));
    let held = claims.handovers([&a]).await.unwrap();
    let within = HandoverHold::Within(held.authority());
    let free = claims.handover_within(&b, within).await.unwrap();

    assert!(free.is_some());
    let refused = claims.handover_within(&b, within).await.unwrap_err();
    assert!(refused.to_string().contains("space b"), "{refused:#}");
}

#[tokio::test]
async fn an_authority_covers_nothing_once_its_hand_overs_are_released() {
    let (_dir, claims) = claims().await;
    let a = id("a");
    let held = claims.handovers([&a]).await.unwrap();
    let within = HandoverHold::Within(held.authority());
    held.release().await.unwrap();

    assert!(claims.handover_within(&a, within).await.unwrap().is_some());
}
