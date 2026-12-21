use crate::config::overload::Overload;
use crate::executions::ExecutionKind;
use crate::stand_in::Fixture;
use crate::warnings::*;
use shoal_daemon_base::callers::Caller;
use shoal_protocol::space_names::SpaceSelector;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

async fn run_agent(
    fixture: &Fixture,
    workspace: &crate::model::Workspace,
) -> crate::executions::StartedExecution {
    let agent = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    fixture
        .agents
        .track_agent(
            &*fixture.daemon,
            &agent.plan.id,
            &shoal_protocol::executions::TrackedAgent::named("claude"),
            &workspace.id,
            &workspace.name,
            false,
            Duration::ZERO,
        )
        .await;
    agent
}

#[tokio::test]
async fn only_disk_warnings_wake_an_idle_agent_and_only_where_it_writes_a_worktree() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = fixture.workspace("busy").await;
    let _agent = run_agent(&fixture, &workspace).await;
    let reviewer = fixture.workspace("review").await;
    fixture.update_space(&reviewer.id, |space| {
        space.accesses = serde_json::from_value(serde_json::json!([{
            "worktree": {"id": reviewer.repository.worktree.id, "number": 2,
                "path": reviewer.path},
            "access": "read", "hold": true,
        }]))
        .unwrap();
    });
    let _reviewer_agent = run_agent(&fixture, &reviewer).await;
    let busy = SpaceSelector::id(&workspace.id);
    let chat = fixture.chat("talk").await;
    let _chat_agent = fixture
        .agents
        .track_unconnected(
            &chat.as_str().into(),
            &chat,
            &"talk".into(),
            crate::agent::Agent::from("claude"),
        )
        .await;
    // A tracked command runs beside the agent.
    let _command = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let unread = |space| {
        let agents = &fixture.agents;
        async move { agents.unread_messages(space).await.unwrap() }
    };
    let settings = Overload::default();
    let mut warnings = Warnings::default();
    let now = Instant::now();
    warnings
        .warn(
            &fixture.agents,
            &*fixture.daemon,
            now,
            Signal::Memory,
            &memory(&settings, false),
        )
        .await;
    warnings
        .warn(
            &fixture.agents,
            &*fixture.daemon,
            now,
            Signal::Cpu,
            &cpu(&settings),
        )
        .await;
    assert_eq!(
        fixture
            .agents
            .agent_messages(&*fixture.daemon, &busy)
            .await
            .unwrap()
            .len(),
        2
    );
    assert!(!unread(&workspace.id).await.wakes);
    assert!(!unread(&chat).await.wakes);
    warnings
        .warn(
            &fixture.agents,
            &*fixture.daemon,
            now,
            Signal::Disk,
            &disk(&settings, "1.0 GiB available at /"),
        )
        .await;
    let workspace_unread = unread(&workspace.id).await;
    assert!(workspace_unread.wakes);
    let message = &workspace_unread.alerts[2].message;
    assert!(
        message.contains(r#"shoal cleanup outputs "$SHOAL_SPACE""#),
        "{message}"
    );
    assert!(message.contains("builds finish"), "{message}");
    assert!(!message.ends_with(HEADS_UP), "{message}");
    // A space that writes no worktree has no build output to clean: its
    // agent reads the warning as a heads-up at its next turn.
    for space in [&chat, &reviewer.id] {
        let space_unread = unread(space).await;
        assert!(!space_unread.wakes, "{space}");
        let message = &space_unread.alerts[2].message;
        assert!(message.ends_with(HEADS_UP), "{message}");
    }
}

#[test]
fn warnings_are_single_lines_within_the_message_limit() {
    let settings = Overload::default();
    let path = format!("/{}", "x".repeat(200));
    for warning in [
        memory(&settings, false),
        memory(&settings, true),
        cpu(&settings),
        disk(&settings, &format!("3.2 GiB available at {path}")),
    ] {
        for writes in [true, false] {
            crate::validate::message(&warning.for_space(writes).message).unwrap();
        }
    }
}

#[test]
fn a_memory_warning_names_the_stall_levels_and_holds_admission() {
    let mut settings = Overload::default();
    (
        settings.warning.memory_stall_percent,
        settings.memory.stall_percent,
    ) = (4, 9);
    let text = memory(&settings, false).for_space(true).message;
    assert!(text.contains(HELD), "{text}");
    if cfg!(not(target_os = "macos")) {
        assert!(text.contains("4% of the time"), "{text}");
        assert!(text.contains("9% of the time"), "{text}");
    }
}

#[tokio::test]
async fn a_load_warning_to_a_chat_below_wakes_no_coordinator() {
    let fixture = Fixture::new().await;
    let running = |name: &'static str| {
        let fixture = &fixture;
        async move {
            let chat = fixture.chat(name).await;
            let agent = crate::agent::Agent::from("claude");
            let tracked = (fixture.agents)
                .track_unconnected(&name.into(), &chat, &name.into(), agent)
                .await;
            (chat, tracked)
        }
    };
    let (coordinator, _coordinator_agent) = running("coordinator").await;
    let (child, _child_agent) = running("child").await;
    fixture.place_below(&child, &coordinator).await;
    let settings = Overload::default();
    let mut warnings = Warnings::default();
    let now = Instant::now();
    warnings
        .warn(
            &fixture.agents,
            &*fixture.daemon,
            now,
            Signal::Memory,
            &memory(&settings, false),
        )
        .await;
    let unread = |space| {
        let agents = &fixture.agents;
        async move { agents.unread_messages(space).await.unwrap() }
    };
    let (coordinators, childs) = (unread(&coordinator).await, unread(&child).await);
    assert_eq!(childs.alerts.len(), 1, "{:?}", childs.alerts);
    assert!(!childs.wakes);
    // The coordinator reads only its own warning, at its next turn.
    assert_eq!(coordinators.alerts.len(), 1, "{:?}", coordinators.alerts);
    assert!(!coordinators.wakes);
}

#[test]
fn a_memory_warning_counts_the_entries_it_holds_and_asks_no_heads_up() {
    let settings = Overload::default();
    let alert = memory(&settings, false).holding(18).for_space(false);
    let text = alert.message;
    assert!(text.contains("18 queued entries"), "{text}");
    assert!(!text.contains(HEADS_UP), "{text}");
    assert!(!alert.wakes);
    let alone = memory(&settings, false).holding(1).for_space(true).message;
    assert!(alone.contains("1 queued entry"), "{alone}");
    let none = memory(&settings, false).for_space(true).message;
    assert!(none.ends_with(HEADS_UP), "{none}");
}
