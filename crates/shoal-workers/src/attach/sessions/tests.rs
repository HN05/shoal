use super::*;
use crate::{model::Protection, sessions::HostName};

mod queued_starts;

fn agent_in(window: &str, execution: &str) -> Session {
    Session {
        agent: Some("claude".into()),
        execution: Some(execution.into()),
        ..Session::open(
            "work".into(),
            0,
            &Origin::created(HostName::Tmux, window.into()),
        )
    }
}

#[test]
fn an_agent_session_is_found_by_its_execution_whatever_its_name() {
    // Two windows of one host share the name `work`.
    let stopped = Session {
        stopped: Some(Protection {
            cause: shoal_protocol::agent_ends::EndCause::Pressure {
                load: shoal_protocol::agent_ends::Load::Memory,
                reading: None,
            },
            between_turns: true,
        }),
        ..agent_in("@1", "stopped")
    };
    let running = agent_in("@2", "running");
    let found = |sessions: Vec<Session>, execution: &str| {
        agent_session(sessions, Some(&execution.into())).map(|session| session.execution)
    };

    assert_eq!(found(vec![stopped, running.clone()], "stopped"), None);
    let resumed = vec![running, agent_in("@1", "stopped")];
    assert_eq!(found(resumed, "stopped"), Some(Some("stopped".into())));
}

#[test]
fn an_attach_offers_only_the_sessions_of_the_agent_while_one_shows_it() {
    let left = Session::open(
        "work".into(),
        1,
        &Origin::created(HostName::Rex, "block:1".into()),
    );
    let running = agent_in("block:2", "running");
    let executions = |sessions: &[Session]| -> Vec<Option<ExecutionId>> {
        offered(sessions)
            .into_iter()
            .map(|session| session.execution.clone())
            .collect()
    };

    assert_eq!(
        executions(&[left.clone(), running]),
        vec![Some("running".into())]
    );
    assert_eq!(executions(&[left.clone(), left]), vec![None, None]);
}

#[test]
fn an_attach_waits_only_for_an_agent_its_resume_started() {
    let queued = ResumeOutcome::Queued {
        entries: Vec::new(),
        commands: Vec::new(),
    };
    let nothing = ResumeOutcome::Nothing {
        reason: "no stopped agents".into(),
    };
    let commands = ResumeOutcome::Commands {
        commands: vec![vec!["cargo".into(), "test".into()]],
    };

    assert!(resumed(&queued));
    assert!(!resumed(&nothing));
    assert!(!resumed(&commands));
}

fn here(session: Option<Box<Session>>, agent_move: AgentMove) -> Found<()> {
    Found::Here {
        target: (),
        session,
        agent_move,
    }
}

#[test]
fn an_attach_follows_a_space_another_machine_runs_now() {
    let found = Found::<()>::Elsewhere("laptop".into());
    assert_eq!(next(found, true), Next::Follow("laptop".into()));
}

#[test]
fn an_attach_waits_while_a_move_takes_the_space_away() {
    let moving = here(None, AgentMove::Away);
    assert!(moving.goes_away());
    assert_eq!(next(moving, true), Next::Wait { gone: false });
    assert_eq!(next(Found::<()>::Gone, true), Next::Wait { gone: true });
    // A space removed here without a move has nowhere to follow.
    assert_eq!(next(Found::<()>::Gone, false), Next::End);
}

#[test]
fn an_attach_brings_back_the_agent_of_a_space_a_failed_move_left_here() {
    let stayed = || here(None, AgentMove::None);
    let restore = Next::Restore {
        target: (),
        or_end: true,
    };
    assert_eq!(next(stayed(), true), restore);
    // Without a move, an agent that left its session stays where it is.
    assert_eq!(next(stayed(), false), Next::End);
}

#[test]
fn an_attach_shows_the_agent_session_that_runs_here() {
    let running = Box::new(agent_in("@1", "running"));
    let found = here(Some(running.clone()), AgentMove::Away);
    assert_eq!(next(found, true), Next::Show((), running));
}
