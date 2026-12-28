use crate::config::overload::Overload;
use crate::daemon::scope::Caller;
use crate::daemon::warnings::*;
use crate::daemon::{
    executions::ExecutionKind,
    test_support::{manager, repository},
};
use std::time::Duration;

#[tokio::test]
async fn running_agents_are_warned_once_per_signal_until_it_clears() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut agents = Vec::new();
    for name in ["first", "second", "idle"] {
        let workspace = manager
            .create_workspace(&repo.id, name.into(), None, None, None)
            .await
            .unwrap();
        if name != "idle" {
            let execution = manager
                .agents
                .begin_execution(
                    &*manager,
                    workspace.id.as_str(),
                    None,
                    ExecutionKind::Command,
                    Caller::root(),
                )
                .await
                .unwrap();
            // The execution's stop receiver keeps the agent connected.
            agents.push((workspace, execution));
        }
    }
    let claude = shoal_protocol::executions::TrackedAgent::named("claude");
    let track = |index: usize| {
        let (workspace, execution) = &agents[index];
        manager.agents.track_agent(
            &*manager,
            &execution.plan.id,
            &claude,
            &workspace.id,
            &workspace.name,
            false,
            Duration::ZERO,
        )
    };
    let settings = Overload::default();
    let count = |name: &'static str| {
        let manager = manager.clone();
        async move {
            manager
                .agents
                .agent_messages(&*manager, &manager.named(name).await)
                .await
                .unwrap()
                .len()
        }
    };
    track(0).await;
    warn(
        &manager.agents,
        &*manager,
        Signal::Memory,
        &memory(&settings, false),
    )
    .await;
    let delivered = manager
        .agents
        .agent_messages(&*manager, &manager.named("first").await)
        .await
        .unwrap();
    manager
        .agents
        .mark_agent_messages_delivered(
            &*manager,
            &manager.named("first").await,
            vec![shoal_protocol::alerts::MarkedAlert::of(&delivered[0])],
        )
        .await
        .unwrap();
    // While pressure lasts, only an agent started since is warned, and each
    // signal is news of its own.
    track(1).await;
    warn(
        &manager.agents,
        &*manager,
        Signal::Memory,
        &memory(&settings, false),
    )
    .await;
    warn(
        &manager.agents,
        &*manager,
        Signal::Disk,
        &disk(&settings, "1".into(), "1.0 GiB available at /"),
    )
    .await;
    assert_eq!(count("first").await, 1);
    assert_eq!(count("second").await, 2);
    assert_eq!(count("idle").await, 0);
    // Once memory pressure clears, its return is news again.
    assert!(reported(&manager.agents, Signal::Memory));
    clear(&manager.agents, Signal::Memory, |_| false).await;
    assert!(!reported(&manager.agents, Signal::Memory));
    assert!(reported(&manager.agents, Signal::Disk));
    warn(
        &manager.agents,
        &*manager,
        Signal::Memory,
        &memory(&settings, false),
    )
    .await;
    assert_eq!(count("first").await, 2);
}
