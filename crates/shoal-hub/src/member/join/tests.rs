use std::pin::pin;

use shoal_core::config::Config;
use shoal_daemon_base::claims::ClaimKind;
use shoal_protocol::hub::link::Reply;

use super::{MEMBERSHIP, joinable};
use crate::{
    membership::{self, Joined},
    stand_in::{self, HANG},
    test_support::{join_stand_in, joined},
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
    let kept = machine.store.read(|db| membership::load(db)).await.unwrap();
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

/// Why `joinable` refuses a join, none when it takes it.
fn refusal(updated: bool, is_hub: bool, joined: Option<&Joined>) -> Option<String> {
    joinable(updated, is_hub, joined)
        .err()
        .map(|refused| refused.to_string())
}

#[test]
fn a_join_is_refused_once_an_update_replaced_the_binary() {
    let refused = refusal(true, false, None).unwrap();
    assert!(refused.contains("an update replaced Shoal"), "{refused}");
    assert_eq!(refusal(false, false, None), None);
}

#[test]
fn a_join_is_refused_on_the_hub() {
    let refused = refusal(false, true, None).unwrap();
    assert!(refused.contains("is the hub"), "{refused}");
}

#[test]
fn a_join_is_refused_until_the_hub_revoked_the_membership_it_holds() {
    let refused = refusal(false, false, Some(&joined("laptop", false))).unwrap();
    assert!(refused.contains("joined the hub already"), "{refused}");
    assert_eq!(refusal(false, false, Some(&joined("laptop", true))), None);
}
