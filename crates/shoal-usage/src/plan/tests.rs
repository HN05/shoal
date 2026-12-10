use shoal_ids::{agent_session_ids::AgentSessionId, space_ids::SpaceId};
use shoal_protocol::agent::Agent;

use super::*;

const ENDED: UnixTime = UnixTime::from_seconds(100);

fn session(execution: &str, current: bool) -> ReportedSession {
    ReportedSession {
        agent: "claude".into(),
        session: AgentSessionId::from("s1"),
        execution: Some(ExecutionId::from(execution)),
        current,
        continued_from: None,
    }
}

fn turn_ended(execution: Option<&str>) -> Cause {
    Cause::TurnEnded {
        execution: execution.map(ExecutionId::from),
        ended: ENDED,
    }
}

fn position(execution: &str, stage: Stage) -> Position {
    Position {
        space: SpaceId::from("space"),
        session: AgentSessionId::from("s1"),
        agent: Agent::from("claude"),
        execution: ExecutionId::from(execution),
        stage,
        files: BTreeMap::new(),
    }
}

#[test]
fn an_agent_runs_while_its_execution_is_recorded_and_no_end_is() {
    let ran = session("e1", false);
    let reading = position("e1", Stage::Reading);
    assert_eq!(standing(&ran, Some(&reading), true), Standing::Running);
    assert_eq!(standing(&ran, None, true), Standing::Running);
    assert_eq!(standing(&ran, Some(&reading), false), Standing::Ended);
    let ended = position("e1", Stage::Ended);
    assert_eq!(standing(&ran, Some(&ended), true), Standing::Ended);
    let finished = position("e1", Stage::Finished);
    assert_eq!(standing(&ran, Some(&finished), false), Standing::Finished);
}

#[test]
fn a_session_a_later_execution_resumed_runs_again() {
    let finished = position("e1", Stage::Finished);
    assert_eq!(
        standing(&session("e2", true), Some(&finished), true),
        Standing::Running
    );
}

#[test]
fn a_turn_settles_the_session_its_agent_runs() {
    let ran = session("e1", true);
    let settle = Some(Step::Settle { ended: ENDED });
    assert_eq!(
        step(&turn_ended(Some("e1")), &ran, Standing::Running, false),
        settle
    );
    assert_eq!(
        step(&turn_ended(None), &ran, Standing::Running, false),
        settle
    );
    assert_eq!(
        step(&turn_ended(Some("e2")), &ran, Standing::Running, false),
        None
    );
    assert_eq!(
        step(&turn_ended(Some("e2")), &ran, Standing::Running, true),
        Some(Step::Read)
    );
}

#[test]
fn a_running_agents_session_is_only_read_while_it_holds_unread_bytes() {
    let ran = session("e1", true);
    for cause in [Cause::Started, Cause::Exited] {
        assert_eq!(step(&cause, &ran, Standing::Running, false), None);
        assert_eq!(
            step(&cause, &ran, Standing::Running, true),
            Some(Step::Read)
        );
    }
}

#[test]
fn an_ended_agents_session_is_finished_once() {
    let ran = session("e1", false);
    for cause in [Cause::Started, Cause::Exited, turn_ended(Some("e1"))] {
        assert_eq!(
            step(&cause, &ran, Standing::Ended, false),
            Some(Step::Finish)
        );
        assert_eq!(step(&cause, &ran, Standing::Finished, false), None);
    }
}

#[test]
fn a_reading_takes_the_unfinished_sessions_the_space_forgot() {
    let forgotten = Position {
        session: AgentSessionId::from("s2"),
        ..position("e0", Stage::Ended)
    };
    let listed = session("e1", true);
    let taken = sessions(
        vec![listed.clone()],
        &[position("e1", Stage::Reading), forgotten],
    );
    let expected = ReportedSession {
        session: AgentSessionId::from("s2"),
        ..session("e0", false)
    };
    assert_eq!(taken, [listed, expected]);
}

fn files(files: &[(&str, u64)]) -> BTreeMap<PathBuf, u64> {
    (files.iter())
        .map(|(file, size)| (PathBuf::from(file), *size))
        .collect()
}

fn recorded(to: u64, unfinished: bool) -> BTreeMap<PathBuf, Recorded> {
    let recorded = Recorded {
        to,
        unfinished,
        held: Vec::new(),
    };
    BTreeMap::from([(PathBuf::from("main.jsonl"), recorded)])
}

#[test]
fn a_file_holds_unread_bytes_unless_its_reading_ended_at_its_end() {
    let read = recorded(100, false);
    assert!(!unread(&files(&[("main.jsonl", 100)]), &read));
    assert!(unread(&files(&[("main.jsonl", 120)]), &read));
    assert!(unread(&files(&[("main.jsonl", 40)]), &read));
    assert!(unread(
        &files(&[("main.jsonl", 100), ("agent.jsonl", 10)]),
        &read
    ));
}

#[test]
fn a_file_whose_reading_left_a_response_unfinished_is_read_again() {
    assert!(unread(&files(&[("main.jsonl", 100)]), &recorded(100, true)));
}
