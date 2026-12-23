//! Each test commits a request's routing, decision or withdrawal, drops its
//! follow-ups as a crash right after the commit would, and reopens the
//! daemon on the same store, which still delivers the notice that the write
//! recorded.
use crate::daemon::Manager;
use crate::daemon::test_support::{away_on_offline_machine, manager, overload::restart};
use shoal_coordination::approvals::text::RequestText;
use shoal_coordination::approvals::{ApprovalRequest, Target};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::link::Call;
use shoal_protocol::hub::notices::{Fallback, HandBack, Notice};

use super::approvals::{owners, sample, save};

/// The pending request `key` of the workspace `owner`, whose agent is
/// `worker`, beside the workspace `other`, whose agent is `other`.
async fn requested(manager: &Manager, key: &str) -> ApprovalRequest {
    let mut request = sample(&SpaceId::from("owner"), Target::Simulator);
    request.key = key.into();
    let saved = request.clone();
    (manager.store)
        .write(move |db| {
            owners(db)?;
            save(db, &saved)
        })
        .await
        .unwrap();
    stored(manager, key).await
}

async fn stored(manager: &Manager, key: &str) -> ApprovalRequest {
    let request = manager.coordination.approval_by_key(key).await.unwrap();
    request.unwrap()
}

/// The messages that reach the agent `name`, which then has them.
async fn delivered(manager: &Manager, name: &str) -> Vec<String> {
    let agent = manager.named(name).await;
    let messages = (manager.agents.agent_messages(manager, &agent))
        .await
        .unwrap();
    let ids = (messages.iter())
        .map(shoal_protocol::alerts::MarkedAlert::of)
        .collect();
    (manager
        .agents
        .mark_agent_messages_delivered(manager, &agent, ids))
    .await
    .unwrap();
    messages.into_iter().map(|alert| alert.message).collect()
}

#[tokio::test]
async fn a_restart_after_routing_elsewhere_sends_the_announcement_with_its_hand_back() {
    use shoal_hub::test_support::{held_calls, send_outbox};
    let (_root, manager) = manager().await;
    away_on_offline_machine(&manager, None).await;
    let request = requested(&manager, "routed").await;
    let away = SpaceId::from("away");

    let routed = manager
        .coordination
        .commit_route_for_test(&request.key, &away);
    drop(routed.await.unwrap());
    let reopened = restart(&manager).await;
    send_outbox(&reopened.hub, &*reopened).await;

    let held = held_calls(&reopened.store.state());
    let events: Vec<_> = (held.iter())
        .filter_map(|(_, call)| match call {
            Call::DeliverNotice {
                notice: Notice::Event { told, fallback },
                ..
            } => Some((told.above.clone(), fallback.clone())),
            _ => None,
        })
        .collect();
    let hand_back = HandBack {
        approval: request.key.clone(),
        decider: away.clone(),
    };
    assert_eq!(events, [(away, Fallback::HandBack(Box::new(hand_back)))]);
    reopened.store.shutdown().await;
}

#[tokio::test]
async fn a_restart_after_a_decision_tells_the_requester_once() {
    let (_root, manager) = manager().await;
    let request = requested(&manager, "decided").await;

    let decided = manager
        .coordination
        .commit_decision_for_test(&request.key, true);
    drop(decided.await.unwrap());
    let reopened = restart(&manager).await;

    let decided = stored(&reopened, &request.key).await;
    assert_eq!(
        delivered(&reopened, "worker").await,
        [decided.decision_message()]
    );
    assert!(delivered(&reopened, "worker").await.is_empty());
    reopened.store.shutdown().await;
}

#[tokio::test]
async fn a_restart_after_a_withdrawal_tells_the_decider_once_after_its_announcement() {
    let (_root, manager) = manager().await;
    let request = requested(&manager, "withdrawn").await;
    let other = SpaceId::from("other");

    let routed = manager
        .coordination
        .commit_route_for_test(&request.key, &other);
    drop(routed.await.unwrap());
    let announced = stored(&manager, &request.key).await;
    let withdrawn = manager
        .coordination
        .commit_withdrawal_for_test(&request.key);
    drop(withdrawn.await.unwrap());
    let reopened = restart(&manager).await;

    let withdrawn = stored(&reopened, &request.key).await;
    let told = format!(
        "{}: {}",
        withdrawn.space_name(),
        withdrawn.withdrawal_notification()
    );
    assert_eq!(
        delivered(&reopened, "other").await,
        [announced.routed_message(), told]
    );
    assert!(delivered(&reopened, "other").await.is_empty());
    reopened.store.shutdown().await;
}
