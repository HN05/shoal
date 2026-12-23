use super::*;
use crate::stand_in::Fixture;
use shoal_protocol::{events::AgentEvent, state::ExecutionState};
use shoal_store::test_support::seeds;

#[tokio::test(start_paused = true)]
async fn how_long_agents_ran_is_read_again_only_once_the_reading_is_old() {
    let fixture = Fixture::new().await;
    let agents = &fixture.agents;
    let space = fixture.workspace("a").await.id;
    assert!(agents.recent_agent_time().await.unwrap().is_empty());

    let started = AgentEvent {
        source: None,
        name: "claude".into(),
        execution_id: Some("e1".into()),
        mode: None,
        exit_code: None,
        oom_kills: 0,
        cause: None,
    };
    let id = space.clone();
    (agents.store)
        .write(move |db| seeds::bare_execution(db, "e1", &id, ExecutionState::Running))
        .await
        .unwrap();
    let kind = shoal_daemon_base::events::EventKind::AgentStarted;
    shoal_daemon_base::events::record_agent(&agents.store, &space, kind, started).await;

    assert!(agents.recent_agent_time().await.unwrap().is_empty());
    tokio::time::advance(AGENT_TIME_STANDS).await;
    assert_eq!(agents.recent_agent_time().await.unwrap().len(), 1);
}
