use super::*;
use crate::model::{Protection, Workspace};
use crate::state::WorkspaceState;
use shoal_protocol::agent_ends::{EndCause, Load};

fn space() -> Space {
    Space::from(Workspace::new_record(
        "repository".into(),
        "agents".into(),
        "/work/agents".into(),
        crate::model::Head::Branch("agents".into()),
        WorkspaceState::Ready,
    ))
}

fn running(space: &Space, execution: &str, agent: Option<&str>) -> RunningAgent {
    RunningAgent {
        execution: execution.into(),
        space_id: space.id.clone(),
        agent: agent.map(Into::into),
        restorable: true,
        state: None,
        interrupted: false,
        origin: None,
        stopped: None,
        restarted_from: Vec::new(),
    }
}

fn stopped(space: &Space, execution: &str, agent: &str) -> RunningAgent {
    RunningAgent {
        stopped: Some(Protection {
            cause: EndCause::Pressure {
                load: Load::Memory,
                reading: None,
            },
            between_turns: false,
        }),
        ..running(space, execution, Some(agent))
    }
}

fn chosen_execution(
    space: &Space,
    agents: Vec<RunningAgent>,
    wanted: Option<&str>,
) -> Result<String, String> {
    let wanted = wanted.map(Agent::from);
    chosen(space, agents, wanted.as_ref()).map(|running| running.execution.to_string())
}

#[test]
fn a_restart_of_a_named_agent_restarts_only_that_agent() {
    let space = space();
    let agents = || vec![running(&space, "claude-run", Some("claude"))];
    assert_eq!(
        chosen_execution(&space, agents(), Some("claude")),
        Ok("claude-run".into())
    );
    assert_eq!(
        chosen_execution(&space, agents(), None),
        Ok("claude-run".into())
    );
    assert_eq!(
        chosen_execution(&space, agents(), Some("codex")),
        Err("no codex agent runs there".into())
    );
}

#[test]
fn a_connected_agent_of_another_name_hides_a_disconnected_execution() {
    let space = space();
    let gone = running(&space, "gone", None);
    let agents = vec![gone.clone(), running(&space, "codex-run", Some("codex"))];
    assert_eq!(
        chosen_execution(&space, agents, Some("claude")),
        Err("no claude agent runs there".into())
    );
    assert_eq!(
        chosen_execution(&space, vec![gone], Some("claude")),
        Ok("gone".into())
    );
}

#[test]
fn a_stopped_agent_says_why_only_for_a_restart_of_its_own_name() {
    let space = space();
    let agents = || vec![stopped(&space, "claude-run", "claude")];
    let claude = chosen_execution(&space, agents(), Some("claude")).unwrap_err();
    assert!(claude.contains("shoal queue start"), "{claude}");
    assert_eq!(
        chosen_execution(&space, agents(), Some("codex")),
        Err("no codex agent runs there".into())
    );
    assert_eq!(
        chosen_execution(&space, Vec::new(), None),
        Err("no agent runs there".into())
    );
}

#[test]
fn an_agent_without_a_resume_command_restarts_only_fresh() {
    let space = space();
    let custom = RunningAgent {
        restorable: false,
        ..running(&space, "custom-run", Some("custom"))
    };
    let refused = restartable(&space, &custom, false).unwrap_err();
    assert!(refused.contains("--fresh"), "{refused}");
    assert_eq!(
        restartable(&space, &custom, true),
        Ok(Agent::from("custom"))
    );
    let gone = running(&space, "gone-run", None);
    assert!(restartable(&space, &gone, true).is_err());
}
