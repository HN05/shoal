use shoal_protocol::launches::PooledRole;

use super::*;
use crate::queue::{Readiness, placements::PooledStart, store::QueueLifecycle};
use shoal_store::transitions::Transition;

/// Queue the agent of the new `workspace` as a pooled start in `role`.
async fn pooled(fixture: &Fixture, workspace: &Workspace, role: PooledRole) -> QueueEntry {
    let launch = QueuedLaunch {
        pooled: Some(role),
        ..QueuedLaunch::new("claude".parse().unwrap())
    };
    let space = fixture.space(&workspace.id);
    (fixture.agents)
        .queue_start_agent(&*fixture.daemon, (&space, true), launch, (None, Vec::new()))
        .await
        .unwrap()
        .entry
        .unwrap()
}

async fn stands(fixture: &Fixture, workspace: &Workspace) -> Option<PooledStart> {
    fixture.agents.pooled_start(&workspace.id).await.unwrap()
}

#[tokio::test]
async fn a_pooled_start_waits_for_a_claim_and_its_release_sends_it_to_admission() {
    let fixture = Fixture::new().await;
    let child = fixture.workspace("child").await;
    let entry = pooled(&fixture, &child, PooledRole::Waits).await;
    assert_eq!(stands(&fixture, &child).await, Some(PooledStart::Waits));
    let readiness = fixture
        .agents
        .opening_readiness(&*fixture.daemon, &child.id);
    assert!(
        matches!(readiness.await.unwrap(), Some(Readiness::Waiting(_))),
        "the preparation waits for the claim too"
    );
    fixture.agents.release_placement(&child.id).await.unwrap();
    assert_eq!(stands(&fixture, &child).await, Some(PooledStart::Preparing));
    let id = entry.id.clone();
    let at_once: bool = (fixture.agents.store)
        .read(move |db| {
            let record = crate::queue::store::record::get(db, &id)?;
            Ok(record.is_some_and(|record| record.entry().starts_at_once))
        })
        .await
        .unwrap();
    assert!(!at_once, "the claim leaves its admission to the queue");
}

#[tokio::test]
async fn a_pooled_start_names_the_pool_and_refuses_to_start_now() {
    let fixture = Fixture::new().await;
    let child = fixture.workspace("child").await;
    let entry = pooled(&fixture, &child, PooledRole::Waits).await;
    let listed = (fixture.agents.queue_entries(&*fixture.daemon))
        .await
        .unwrap()
        .into_iter()
        .find(|listed| listed.id == entry.id)
        .unwrap();
    assert_eq!(listed.blockers, ["its setup", "the hub's pool"]);
    let refusal = (fixture.agents)
        .queue_start(&*fixture.daemon, entry.id.as_str(), false)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        refusal.contains("is blocked by its setup and the hub's pool"),
        "{refusal}"
    );
}

#[tokio::test]
async fn a_claimed_start_prepares_without_waiting_for_a_claim() {
    let fixture = Fixture::new().await;
    let child = fixture.workspace("child").await;
    pooled(&fixture, &child, PooledRole::Claimed).await;
    assert_eq!(stands(&fixture, &child).await, Some(PooledStart::Preparing));
}

#[tokio::test]
async fn a_space_without_its_launch_has_started_and_none_stands_without_the_space() {
    let fixture = Fixture::new().await;
    let child = fixture.workspace("child").await;
    assert_eq!(stands(&fixture, &child).await, Some(PooledStart::Started));
    let gone = SpaceId::from("gone".to_owned());
    assert_eq!(fixture.agents.pooled_start(&gone).await.unwrap(), None);
}

#[tokio::test]
async fn a_pooled_chats_launch_waits_for_a_claim_too() {
    let fixture = Fixture::new().await;
    let chat = fixture.stopped_chat("talk", "chat", None).await;
    let launch = QueuedLaunch {
        pooled: Some(PooledRole::Waits),
        ..QueuedLaunch::new("claude".parse().unwrap())
    };
    let space = fixture.space(&chat);
    (fixture.agents)
        .queue_start_agent(
            &*fixture.daemon,
            (&space, false),
            launch,
            (None, Vec::new()),
        )
        .await
        .unwrap();
    let stands = fixture.agents.pooled_start(&chat).await.unwrap();
    assert_eq!(stands, Some(PooledStart::Waits));
}

#[tokio::test]
async fn a_repository_at_its_limit_has_no_room_for_a_claim() {
    let fixture = Fixture::new().await;
    let limited = fixture.repository_named("limited").await;
    limit_globally(&fixture, 3);
    fixture.configure_repository(&limited.id, "agent.max_heavy_running = 1\n");
    let daemon = &*fixture.daemon;
    assert!(
        fixture
            .agents
            .repository_has_room(daemon, &limited.id)
            .await
            .unwrap()
    );
    let workspace = fixture.workspace_in(&limited, "one").await;
    let admission = fixture
        .agents
        .queue_add(daemon, launch_in(&workspace, false));
    assert!(admitted(&admission.await.unwrap()));
    assert!(
        !fixture
            .agents
            .repository_has_room(daemon, &limited.id)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_held_claim_waits_for_a_claim_again_but_one_admitted_stays_admitted() {
    let fixture = Fixture::new().await;
    let child = fixture.workspace("child").await;
    pooled(&fixture, &child, PooledRole::Claimed).await;
    let held = fixture.agents.hold_placement(&child.id).await.unwrap();
    assert!(held);
    assert_eq!(stands(&fixture, &child).await, Some(PooledStart::Waits));
    let admitted = fixture.workspace("admitted").await;
    let entry = pooled(&fixture, &admitted, PooledRole::Claimed).await;
    let id = entry.id.clone();
    (fixture.agents.store)
        .write(move |db| {
            let queued = [QueueState::Queued];
            let moved = QueueLifecycle::transition(db, &id, &queued, QueueState::Starting)?;
            assert_eq!(moved, Transition::Moved);
            Ok(())
        })
        .await
        .unwrap();
    let held = fixture.agents.hold_placement(&admitted.id).await.unwrap();
    assert!(!held, "the queue admitted it, so it stays here");
    assert_eq!(
        stands(&fixture, &admitted).await,
        Some(PooledStart::Preparing)
    );
}
