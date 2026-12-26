//! What the hub holds for a space reaches the machine the space went to,
//! however it went there, once, and never the machine it left.
use std::sync::{Arc, Mutex};

use serde_json::json;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    link::{Call, Reply},
    packages::Destination,
};

use super::{decision, hub, report, send};
use crate::{Hub, packages::handovers::decide::Event, queue, stand_in::StandIn, time::UnixTime};

fn member(id: &str) -> MemberId {
    MemberId::from(id)
}

fn plan() -> SpaceId {
    SpaceId::from("plan")
}

/// The offline laptop has the space `plan` and keeps a package of it.
async fn laptop_with_plan() -> (tempfile::TempDir, Arc<Hub>) {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    send(&hub, "laptop", "plan", b"plan").await.unwrap();
    (root, hub)
}

async fn message_for_plan(hub: &Hub) -> queue::Held {
    let told = json!({
        "above": "plan", "for_user": false, "delivery": "approved",
        "record": {"alert": {"kind": "approval_decided", "message": "approved", "wakes": true}},
    });
    queue::Held {
        sender: hub.own_member().await.unwrap(),
        sender_space: None,
        call: Call::Tell {
            told: serde_json::from_value(told).unwrap(),
        },
        summary: "a message".to_owned(),
    }
}

/// The hub holds a message for the laptop's space `plan`.
async fn laptop_with_a_held_message() -> (tempfile::TempDir, Arc<Hub>) {
    let (root, hub) = laptop_with_plan().await;
    let held = message_for_plan(&hub).await;
    (hub.store)
        .write(move |tx| {
            let now = UnixTime::now();
            queue::push(tx, &member("laptop"), &held, now, now + queue::LIFETIME).map(drop)
        })
        .await
        .unwrap();
    (root, hub)
}

/// What the hub delivers to `machine` once it connects.
async fn delivered(hub: &Hub, machine: &str) -> Vec<String> {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let link = crate::test_support::answering({
        let calls = calls.clone();
        move |call| {
            let Call::Tell { told } = call else {
                panic!("the hub delivered {call:?}");
            };
            calls.lock().unwrap().push(told.above.to_string());
            Reply::Delivered
        }
    });
    let id = member(machine);
    let registration = hub.links.register(&id, machine).unwrap();
    registration.serve_calls(link.opener.clone());
    hub.deliver_held_to(&StandIn::default(), &id).await;
    drop(registration);
    calls.lock().unwrap().clone()
}

async fn claim_for_desk(hub: &Hub) {
    (hub.record_space_claim(&member("desk"), &plan(), (None, Some(0)), 0))
        .await
        .unwrap();
}

/// The new owner reports the space, and the laptop, back, reports its copy
/// before it retires it.
async fn both_report(hub: &Hub) {
    report(hub, "desk", &["plan"]).await;
    report(hub, "laptop", &["plan"]).await;
}

#[tokio::test]
async fn a_hand_over_takes_the_held_message_to_the_machine_it_continues_on() {
    let (_root, hub) = laptop_with_a_held_message().await;
    let (laptop, plan) = (member("laptop"), plan());
    let desk = Destination::Machine(decision("desk"));
    let handover = (hub.record_placed((&laptop, &plan), &desk)).await.unwrap();
    hub.hear_release(&laptop, &plan, handover).await.unwrap();
    assert!(delivered(&hub, "laptop").await.is_empty());
    let continuing = Event::Continue { to: member("desk") };
    hub.record_handover((&laptop, &plan), continuing)
        .await
        .unwrap();
    assert!(delivered(&hub, "laptop").await.is_empty());
    claim_for_desk(&hub).await;
    assert_eq!(delivered(&hub, "desk").await, ["plan"]);
    both_report(&hub).await;
    assert!(delivered(&hub, "laptop").await.is_empty());
    assert!(delivered(&hub, "desk").await.is_empty());
}

#[tokio::test]
async fn a_restore_of_the_offline_machine_s_space_takes_the_held_message_with_it() {
    let (_root, hub) = laptop_with_a_held_message().await;
    claim_for_desk(&hub).await;
    assert!(delivered(&hub, "laptop").await.is_empty());
    assert_eq!(delivered(&hub, "desk").await, ["plan"]);
    both_report(&hub).await;
    assert!(delivered(&hub, "laptop").await.is_empty());
    assert!(delivered(&hub, "desk").await.is_empty());
}

#[tokio::test]
async fn a_takeover_through_the_pool_holds_the_message_for_the_machine_that_wins_the_space() {
    let (_root, hub) = laptop_with_a_held_message().await;
    hub.take_over_through_pool(&member("laptop"), &plan()).await;
    assert!(delivered(&hub, "laptop").await.is_empty());
    assert!(delivered(&hub, "desk").await.is_empty());
    claim_for_desk(&hub).await;
    assert!(delivered(&hub, "laptop").await.is_empty());
    assert_eq!(delivered(&hub, "desk").await, ["plan"]);
    both_report(&hub).await;
    assert!(delivered(&hub, "laptop").await.is_empty());
    assert!(delivered(&hub, "desk").await.is_empty());
}

#[tokio::test]
async fn the_hub_says_a_message_waits_for_the_machine_that_claimed_its_space() {
    let (_root, hub) = laptop_with_plan().await;
    claim_for_desk(&hub).await;
    let laptop = hub.hub_machine(&member("laptop")).await.unwrap();
    let held = message_for_plan(&hub).await;
    let queued = hub.hold_for(&laptop, held).await.unwrap();
    assert_eq!(queued.machine, member("desk"));
}

#[tokio::test]
async fn a_message_for_a_space_that_ended_goes_to_the_machine_it_was_sent_to() {
    let (_root, hub) = laptop_with_a_held_message().await;
    report(&hub, "laptop", &[]).await;
    assert_eq!(delivered(&hub, "laptop").await, ["plan"]);
}
