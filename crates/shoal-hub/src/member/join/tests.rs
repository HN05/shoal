use std::pin::pin;

use shoal_core::config::Config;
use shoal_daemon_base::claims::ClaimKind;
use shoal_protocol::hub::link::Reply;

use super::MEMBERSHIP;
use crate::{
    membership,
    stand_in::{self, HANG, StandIn},
    test_support::join_stand_in,
};

#[tokio::test]
async fn leaving_waits_until_a_join_under_way_ends() {
    let root = tempfile::tempdir().unwrap();
    let machine = stand_in::hub(&root, Config::default()).await;
    let _link = join_stand_in(&machine, "laptop", |_| Reply::Delivered).await;
    // As a join holds it while it waits for the hub's welcome.
    let joining = (machine.claim(ClaimKind::Membership, MEMBERSHIP))
        .await
        .unwrap();

    let mut leaving = pin!(machine.leave_hub());
    tokio::select! {
        left = &mut leaving => panic!("left while a join claimed the membership: {left:?}"),
        () = machine.claims.refused.notified() => {}
    }
    joining.release().await.unwrap();
    let left = tokio::time::timeout(HANG, leaving).await.unwrap().unwrap();

    assert!(left.revoked);
    let kept = machine.store.read(membership::load).await.unwrap();
    assert_eq!(kept, None);
}

#[tokio::test]
async fn holding_the_membership_waits_until_a_join_under_way_ends() {
    let root = tempfile::tempdir().unwrap();
    let machine = stand_in::hub(&root, Config::default()).await;
    // As a join holds it while it waits for the hub's welcome.
    let joining = (machine.claim(ClaimKind::Membership, MEMBERSHIP))
        .await
        .unwrap();

    let mut holding = pin!(machine.hold_membership());
    tokio::select! {
        held = &mut holding => panic!("held while a join claimed the membership: {:?}", held.is_ok()),
        () = machine.claims.refused.notified() => {}
    }
    joining.release().await.unwrap();
    let held = tokio::time::timeout(HANG, holding).await.unwrap();

    assert!(held.is_ok());
}

#[tokio::test]
async fn a_join_once_an_update_replaced_the_binary_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let machine = stand_in::hub(&root, Config::default()).await;
    let daemon = StandIn::default();

    let refused = machine.ensure_joinable(&daemon, true).await.unwrap_err();

    let message = format!("{refused:#}");
    assert!(message.contains("an update replaced Shoal"), "{message}");
    assert!(machine.ensure_joinable(&daemon, false).await.is_ok());
}
