use std::time::Duration;

use shoal_daemon_base::callers::Caller;
use shoal_protocol::executions::TrackedAgent;

use crate::executions::ExecutionKind;
use crate::stand_in::Fixture;

/// Track an agent in the fixture's workspace `space`.
async fn track(fixture: &Fixture, space: &crate::model::Workspace) {
    let daemon = &*fixture.daemon;
    let execution = (fixture.agents)
        .begin_execution(
            daemon,
            space.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let agent = TrackedAgent::named("claude");
    (fixture.agents)
        .track_agent(
            daemon,
            &execution.plan.id,
            &agent,
            &space.id,
            &space.name,
            true,
            Duration::ZERO,
        )
        .await;
    std::mem::forget(execution);
}

/// A space whose usage counts a second agent gives nothing by one's
/// sleep, which frees only that one's memory.
#[tokio::test]
async fn the_agents_running_in_a_space_count_apart_from_other_spaces() {
    let fixture = Fixture::new().await;
    let shared = fixture.workspace("shared").await;
    let alone = fixture.workspace("alone").await;
    track(&fixture, &shared).await;
    track(&fixture, &shared).await;
    track(&fixture, &alone).await;
    assert_eq!(fixture.agents.agents_running_in(&shared.id).await, 2);
    assert_eq!(fixture.agents.agents_running_in(&alone.id).await, 1);
}
