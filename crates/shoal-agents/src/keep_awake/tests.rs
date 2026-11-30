use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::stand_in::Fixture;

async fn has_work(fixture: &Fixture) -> bool {
    has(fixture, Work::TurnsAndWatches).await
}

async fn has(fixture: &Fixture, work: Work) -> bool {
    fixture.agents.agents_have_work(work).await.unwrap()
}

async fn report(fixture: &Fixture, id: &SpaceId, state: AgentState) {
    let space = SpaceSelector::id(id);
    (fixture
        .agents
        .set_agent_state(&*fixture.daemon, &space, state, None, None))
    .await
    .unwrap();
}

#[tokio::test]
async fn a_working_agent_has_work() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("agent").await;
    assert!(!has_work(&fixture).await);
    for (state, work) in [(AgentState::Working, true), (AgentState::Idle, false)] {
        report(&fixture, &workspace.id, state).await;
        assert_eq!(has_work(&fixture).await, work, "{state}");
    }
}

#[tokio::test]
async fn an_idle_agent_has_work_while_it_receives_an_open_prs_activity() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("agent").await;
    fixture
        .recorded
        .open_prs
        .lock()
        .unwrap()
        .insert(workspace.id.clone());
    report(&fixture, &workspace.id, AgentState::Idle).await;
    assert!(has_work(&fixture).await);
    // Once the user walked away under `finish`, only a working turn holds.
    assert!(!has(&fixture, Work::Turns).await);
    report(&fixture, &workspace.id, AgentState::Working).await;
    assert!(has(&fixture, Work::Turns).await);
    // An agent waiting for the user cannot take the PR's activity.
    report(&fixture, &workspace.id, AgentState::Waiting).await;
    assert!(!has_work(&fixture).await);
}
