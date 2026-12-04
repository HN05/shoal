use super::*;
use crate::queue::{placements::PooledStart, store::QueueLifecycle};
use shoal_store::transitions::Transition;

/// Queue the agent of the new `workspace`, as a claimed start does.
async fn claimed(fixture: &Fixture, workspace: &Workspace) -> QueueEntry {
    let launch = QueuedLaunch::new("claude".parse().unwrap());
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
async fn a_claimed_start_stands_queued_while_its_launch_waits() {
    let fixture = Fixture::new().await;
    let child = fixture.workspace("child").await;
    claimed(&fixture, &child).await;
    assert_eq!(stands(&fixture, &child).await, Some(PooledStart::Queued));
}

#[tokio::test]
async fn a_space_without_a_launch_or_an_agent_is_unqueued_and_none_stands_without_it() {
    let fixture = Fixture::new().await;
    let child = fixture.workspace("child").await;
    assert_eq!(stands(&fixture, &child).await, Some(PooledStart::Unqueued));
    let gone = SpaceId::from("gone".to_owned());
    assert_eq!(fixture.agents.pooled_start(&gone).await.unwrap(), None);
}

#[tokio::test]
async fn a_running_setup_is_no_started_agent_but_an_agent_execution_is() {
    let fixture = Fixture::new().await;
    let child = fixture.workspace("child").await;
    let id = child.id.clone();
    let record = move |name: &str, agent: Option<&str>| {
        let mut execution = shoal_protocol::test_support::execution(name, id.as_str());
        execution.agent = agent.map(Into::into);
        execution
    };
    let setup = record("setup", None);
    (fixture.agents.store)
        .write(move |db| seeds::execution(db, &setup))
        .await
        .unwrap();
    assert_eq!(
        stands(&fixture, &child).await,
        Some(PooledStart::Unqueued),
        "a return goes on while setup runs"
    );
    let agent = record("agent", Some("claude"));
    (fixture.agents.store)
        .write(move |db| seeds::execution(db, &agent))
        .await
        .unwrap();
    assert_eq!(stands(&fixture, &child).await, Some(PooledStart::Started));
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
async fn an_admitted_launch_stands_queued_until_its_agent_starts() {
    let fixture = Fixture::new().await;
    let admitted = fixture.workspace("admitted").await;
    let entry = claimed(&fixture, &admitted).await;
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
    assert_eq!(stands(&fixture, &admitted).await, Some(PooledStart::Queued));
}

/// A stop that saved the agent of a pooled start leaves no execution, and
/// its start still stands as started: the space is no cut-off recording.
#[tokio::test]
async fn an_agent_a_stop_saved_stands_as_started() {
    use crate::execution::recovery::LastSession;
    let fixture = Fixture::new().await;
    let child = fixture.workspace("child").await;
    let last = LastSession {
        narrowing: Default::default(),
        mode: "worker".into(),
        model: Default::default(),
        execution: "agent".into(),
        agent: "claude".into(),
        session: Some("s1".into()),
        moved: false,
        copied: None,
        origin: None,
        stop: None,
        turn: None,
        converted: false,
        handoff: None,
    };
    (fixture.agents.save_last_session(&child.id, last))
        .await
        .unwrap();
    assert_eq!(stands(&fixture, &child).await, Some(PooledStart::Started));
}
