use super::*;
use shoal_core::config::{Config, repo::ConfigLayers};
use shoal_protocol::sessions::HostName;

fn settings(text: &str) -> Effective {
    let config = Config::from_toml(text).unwrap();
    config.resolve(&ConfigLayers::default()).unwrap()
}

fn running(agent: &str, state: Option<AgentState>, origin: Option<Origin>) -> RunningAgent {
    RunningAgent {
        execution: "e1".into(),
        space_id: "w1".into(),
        agent: Some(agent.parse().unwrap()),
        restorable: true,
        state,
        interrupted: false,
        origin,
        stopped: None,
        restarted_from: Vec::new(),
    }
}

fn place() -> Origin {
    Origin::created(HostName::Zmx, "fix".into())
}

fn turns(agents: &[RunningAgent], settings: &Effective) -> Vec<Turn> {
    running_turns(&"fix".into(), agents, settings)
}

#[test]
fn only_a_working_or_waiting_agent_runs_a_turn() {
    let states = [
        Some(AgentState::Working),
        Some(AgentState::Waiting),
        Some(AgentState::Idle),
        // A daemon restart forgets the turn until the agent reports again.
        None,
    ];
    let agents: Vec<_> = (states.iter())
        .enumerate()
        .map(|(n, state)| RunningAgent {
            execution: format!("e{n}").into(),
            ..running("claude", *state, Some(place()))
        })
        .collect();
    let executions: Vec<_> = (turns(&agents, &settings("")).into_iter())
        .map(|turn| turn.execution)
        .collect();
    assert_eq!(executions, vec![ExecutionId::from("e0"), "e1".into()]);
}

#[test]
fn the_key_goes_to_the_session_nested_in_the_place() {
    let nested = Origin::created(HostName::Zmx, "nested".into());
    let place = Origin {
        nested: Some(Box::new(nested.clone())),
        ..Origin::created(HostName::Rex, "block".into())
    };
    let agents = [running("codex", Some(AgentState::Working), Some(place))];
    let [turn] = turns(&agents, &settings("")).try_into().unwrap();
    assert_eq!(
        turn.interruption,
        Ok(Interruption::Keys(Keystrokes {
            place: nested,
            key: "\x03".to_owned(),
        }))
    );
}

#[test]
fn an_agent_outside_any_terminal_host_takes_no_keys() {
    let agents = [running("claude", Some(AgentState::Working), None)];
    let turns = turns(&agents, &settings(""));
    let error = refuse_any(&turns).unwrap_err().to_string();
    assert!(error.contains("no terminal session"), "{error}");
}

#[test]
fn an_agent_without_a_known_interrupt_key_takes_no_keys() {
    let agents = [running("custom", Some(AgentState::Working), Some(place()))];
    let settings = settings("[agents.profiles.custom]\ncommand = [\"custom\"]\n");
    let turns = turns(&agents, &settings);
    let error = refuse_any(&turns).unwrap_err().to_string();
    assert!(error.contains("no key that interrupts custom"), "{error}");
}

#[test]
fn an_agent_over_acp_has_its_wrapper_cancel_the_turn_wherever_it_runs() {
    let agents = [running("opencode", Some(AgentState::Waiting), None)];
    let [turn] = turns(&agents, &settings("")).try_into().unwrap();
    assert_eq!(turn.interruption, Ok(Interruption::Cancel));
}

#[test]
fn a_space_without_a_running_turn_refuses_nothing() {
    let agents = [running("claude", Some(AgentState::Idle), None)];
    let turns = turns(&agents, &settings(""));
    assert!(turns.is_empty());
    refuse_any(&turns).unwrap();
}

fn thread(item: u32) -> ItemNumber {
    ItemNumber {
        space: shoal_ids::space_ids::SpaceNumber::new(3),
        item,
    }
}

#[test]
fn an_expected_turn_holds_only_while_its_agent_runs_it_for_its_thread() {
    let (first, second) = (thread(7), thread(8));
    let expected = ExpectedTurn {
        thread: first,
        turn: 3,
    };
    let current = Current {
        state: Some(AgentState::Working),
        turn: Some(3),
        thread: Some(first),
    };
    let cases = [
        (current, true),
        (
            Current {
                state: Some(AgentState::Waiting),
                ..current
            },
            true,
        ),
        (
            Current {
                state: Some(AgentState::Idle),
                ..current
            },
            false,
        ),
        (
            Current {
                turn: Some(4),
                ..current
            },
            false,
        ),
        (
            Current {
                thread: Some(second),
                ..current
            },
            false,
        ),
        (
            Current {
                thread: None,
                ..current
            },
            false,
        ),
        // A daemon restart forgets the turn until the agent reports again.
        (
            Current {
                state: None,
                turn: None,
                ..current
            },
            false,
        ),
    ];

    for (current, holds) in cases {
        let decided = ensure_expected(&"fix".into(), &expected, &current);
        assert_eq!(decided.is_ok(), holds, "{current:?}: {decided:?}");
    }
}
