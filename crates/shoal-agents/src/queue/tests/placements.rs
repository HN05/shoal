use shoal_protocol::launches::PooledRole;

use super::*;
use crate::queue::{Readiness, placements::PooledStart};
use shoal_protocol::progress::Blocker;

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
async fn a_pooled_start_waits_for_a_claim_and_its_release_lets_it_go_at_once() {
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
    fixture
        .agents
        .release_placement(&child.id, true)
        .await
        .unwrap();
    assert_eq!(stands(&fixture, &child).await, Some(PooledStart::Preparing));
    let id = entry.id.clone();
    let at_once: bool = (fixture.agents.store)
        .read(move |db| {
            let row = "SELECT starts_at_once FROM agent_queue WHERE id=?1";
            Ok(db.query_row(row, [id], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert!(at_once, "the claim admitted it");
}

#[tokio::test]
async fn a_claimed_start_starts_at_once_once_prepared() {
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
async fn a_claim_still_preparing_takes_its_repositorys_room() {
    let fixture = Fixture::new().await;
    let limited = fixture.repository_named("limited").await;
    limit_globally(&fixture, 3);
    fixture.configure_repository(&limited.id, "agent.max_heavy_running = 1\n");
    let child = fixture.workspace_in(&limited, "child").await;
    fixture
        .set_state(&child.id, WorkspaceState::Preparing, None)
        .await;
    pooled(&fixture, &child, PooledRole::Claimed).await;
    let daemon = &*fixture.daemon;
    let room = fixture.agents.repository_has_room(daemon, &limited.id);
    assert!(
        !room.await.unwrap(),
        "the claim prepares and starts at once"
    );
}

#[tokio::test]
async fn a_claim_still_preparing_holds_its_slot_from_ordinary_admission() {
    let fixture = Fixture::new().await;
    let limited = fixture.repository_named("limited").await;
    limit_globally(&fixture, 3);
    fixture.configure_repository(&limited.id, "agent.max_heavy_running = 1\n");
    let claimed = fixture.workspace_in(&limited, "claimed").await;
    fixture
        .set_state(&claimed.id, WorkspaceState::Preparing, None)
        .await;
    pooled(&fixture, &claimed, PooledRole::Claimed).await;
    let local = fixture.workspace_in(&limited, "local").await;
    let admission = fixture
        .agents
        .queue_add(&*fixture.daemon, launch_in(&local, false));
    assert!(
        !admitted(&admission.await.unwrap()),
        "the claim took the repository's slot"
    );
}

#[tokio::test]
async fn a_claimed_chat_goes_to_admission_without_holding_its_own_slot() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let chat = fixture.stopped_chat("talk", "chat", None).await;
    let launch = QueuedLaunch {
        pooled: Some(PooledRole::Waits),
        ..QueuedLaunch::new("claude".parse().unwrap())
    };
    let space = fixture.space(&chat);
    let follows = (None, Vec::new());
    let daemon = &*fixture.daemon;
    let queued = fixture
        .agents
        .queue_start_agent(daemon, (&space, false), launch, follows);
    let entry = queued.await.unwrap().entry.unwrap();
    fixture.agents.release_placement(&chat, true).await.unwrap();
    let id = entry.id.clone();
    let at_once: bool = (fixture.agents.store)
        .read(move |db| {
            let row = "SELECT starts_at_once FROM agent_queue WHERE id=?1";
            Ok(db.query_row(row, [id], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert!(
        !at_once,
        "a chat has no preparation to start it at once after"
    );
}

#[tokio::test]
async fn a_claimed_start_with_blockers_waits_for_them_without_holding_a_slot() {
    let fixture = Fixture::new().await;
    let child = fixture.workspace("child").await;
    let launch = QueuedLaunch {
        pooled: Some(PooledRole::Claimed),
        ..QueuedLaunch::new("claude".parse().unwrap())
    };
    let space = fixture.space(&child.id);
    // A queued agent of the repository, which the claim waits for.
    limit_globally(&fixture, 0);
    let other = fixture.workspace("other").await;
    let queued = fixture
        .agents
        .queue_add(&*fixture.daemon, launch_in(&other, false));
    let blocker = Blocker::Space(queued.await.unwrap().entry.unwrap().id.to_string());
    let follows = (None, vec![blocker]);
    let daemon = &*fixture.daemon;
    let queued = fixture
        .agents
        .queue_start_agent(daemon, (&space, true), launch, follows);
    let entry = queued.await.unwrap().entry.unwrap();
    let id = entry.id.clone();
    let at_once: bool = (fixture.agents.store)
        .read(move |db| {
            let row = "SELECT starts_at_once FROM agent_queue WHERE id=?1";
            Ok(db.query_row(row, [id], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert!(!at_once, "a blocked claim holds no slot while it waits");
}

#[tokio::test]
async fn a_claim_whose_setup_failed_or_that_other_work_holds_takes_no_room() {
    let fixture = Fixture::new().await;
    let limited = fixture.repository_named("limited").await;
    limit_globally(&fixture, 3);
    fixture.configure_repository(&limited.id, "agent.max_heavy_running = 2\n");
    let daemon = &*fixture.daemon;
    // A machine's own claim of a start that other work, which takes one of
    // the repository's two slots, still holds.
    let other = fixture.workspace_in(&limited, "other").await;
    let queued = fixture.agents.queue_add(daemon, launch_in(&other, false));
    let blocker = Blocker::Space(queued.await.unwrap().entry.unwrap().id.to_string());
    let held = fixture.workspace_in(&limited, "held").await;
    fixture
        .set_state(&held.id, WorkspaceState::Preparing, None)
        .await;
    let launch = QueuedLaunch {
        pooled: Some(PooledRole::Waits),
        ..QueuedLaunch::new("claude".parse().unwrap())
    };
    let space = fixture.space(&held.id);
    let follows = (None, vec![blocker]);
    let queued = fixture
        .agents
        .queue_start_agent(daemon, (&space, true), launch, follows);
    queued.await.unwrap();
    fixture
        .agents
        .release_placement(&held.id, true)
        .await
        .unwrap();
    let room = fixture.agents.repository_has_room(daemon, &limited.id);
    assert!(room.await.unwrap(), "a held claim reserves nothing");
    let id = held.id.clone();
    let at_once: bool = (fixture.agents.store)
        .read(move |db| {
            let row = "SELECT starts_at_once FROM agent_queue WHERE space_id=?1";
            Ok(db.query_row(row, [id], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert!(!at_once, "its admission waits for its blockers to clear");
    // A claim whose setup failed.
    let failed = fixture.workspace_in(&limited, "failed").await;
    fixture
        .set_state(&failed.id, WorkspaceState::Preparing, None)
        .await;
    pooled(&fixture, &failed, PooledRole::Claimed).await;
    let room = fixture.agents.repository_has_room(daemon, &limited.id);
    assert!(!room.await.unwrap(), "the preparing claim holds its slot");
    // Ready before its post-setup hook lets it go.
    let ready = WorkspaceState::Ready;
    fixture.set_state(&failed.id, ready, None).await;
    let room = fixture.agents.repository_has_room(daemon, &limited.id);
    assert!(
        !room.await.unwrap(),
        "the claim holds its slot through the hook"
    );
    let state = WorkspaceState::Failed;
    fixture
        .set_state(&failed.id, state, Some("setup failed"))
        .await;
    let room = fixture.agents.repository_has_room(daemon, &limited.id);
    assert!(room.await.unwrap(), "a failed setup gives the slot up");
}
