use shoal_protocol::events::SpaceEvent;
use shoal_protocol::state::AgentState;

use super::{AgentStateKind, StoredAgentState};
use crate::kinds::Kind;

/// States as their records keep them: each state, reported by an execution
/// and by an agent Shoal did not launch.
pub(super) fn samples() -> Vec<StoredAgentState> {
    let reported = |space: &str, state, execution: Option<&str>| StoredAgentState {
        space_id: space.into(),
        state,
        execution_id: execution.map(Into::into),
    };
    vec![
        reported("working", AgentState::Working, Some("run-0")),
        reported("waiting", AgentState::Waiting, Some("run-1")),
        reported("idle", AgentState::Idle, None),
    ]
}

fn reported(state: AgentState, execution: &str) -> StoredAgentState {
    StoredAgentState {
        space_id: "space".into(),
        state,
        execution_id: Some(execution.into()),
    }
}

/// The state a journal event of the space names.
fn journaled(
    event: Option<(shoal_ids::space_ids::SpaceId, SpaceEvent)>,
) -> Option<Option<AgentState>> {
    let (space, event) = event?;
    assert_eq!(space.as_str(), "space");
    match event {
        SpaceEvent::AgentState { agent_state } => Some(agent_state.state),
        other => panic!("not an agent state's event: {other:?}"),
    }
}

#[test]
fn a_state_journals_its_first_put_and_each_change_of_state() {
    let working = reported(AgentState::Working, "run");
    let first = AgentStateKind::change_event(None, &working);
    assert_eq!(journaled(first), Some(Some(AgentState::Working)));
    let elsewhere = reported(AgentState::Working, "other");
    let same = AgentStateKind::change_event(Some(&working), &elsewhere);
    assert_eq!(journaled(same), None);
    let idle = reported(AgentState::Idle, "run");
    let changed = AgentStateKind::change_event(Some(&working), &idle);
    assert_eq!(journaled(changed), Some(Some(AgentState::Idle)));
}

#[test]
fn a_removed_state_journals_none() {
    let removed = AgentStateKind::removal_event(&reported(AgentState::Idle, "run"));
    assert_eq!(journaled(removed), Some(None));
}
