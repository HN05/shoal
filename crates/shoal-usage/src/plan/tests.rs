use shoal_ids::agent_session_ids::AgentSessionId;

use super::*;

fn session(execution: &str, current: bool) -> ReportedSession {
    ReportedSession {
        agent: "claude".into(),
        session: AgentSessionId::from("s1"),
        execution: Some(ExecutionId::from(execution)),
        current,
        continued_from: None,
    }
}

const ENDED: UnixTime = UnixTime::from_seconds(100);

fn turn_ended(execution: Option<&str>) -> Cause {
    Cause::TurnEnded {
        execution: execution.map(ExecutionId::from),
        ended: ENDED,
    }
}

#[test]
fn a_turn_settles_the_sessions_its_agent_runs() {
    let ran = session("e1", true);
    assert_eq!(
        step(&turn_ended(Some("e1")), &ran, false),
        Some(Step::Settle { ended: ENDED })
    );
    assert_eq!(step(&turn_ended(Some("e2")), &ran, true), None);
}

#[test]
fn a_turn_without_an_execution_settles_the_current_session() {
    assert_eq!(
        step(&turn_ended(None), &session("e1", true), false),
        Some(Step::Settle { ended: ENDED })
    );
    assert_eq!(step(&turn_ended(None), &session("e1", false), true), None);
}

#[test]
fn an_exit_finishes_the_sessions_its_agent_ran() {
    let exited = Cause::Exited {
        execution: ExecutionId::from("e1"),
        ran: None,
    };
    assert_eq!(
        step(&exited, &session("e1", false), false),
        Some(Step::Finish)
    );
    assert_eq!(step(&exited, &session("e2", true), true), None);
}

#[test]
fn a_start_reads_only_sessions_with_unread_bytes() {
    assert_eq!(step(&Cause::Started, &session("e1", true), false), None);
    assert_eq!(
        step(&Cause::Started, &session("e1", true), true),
        Some(Step::Read)
    );
    assert_eq!(
        step(&Cause::Started, &session("e1", false), true),
        Some(Step::Finish)
    );
}

#[test]
fn an_exit_finishes_the_unreported_sessions_its_agent_ran() {
    let exited = Cause::Exited {
        execution: ExecutionId::from("e1"),
        ran: None,
    };
    let ran = ExecutionId::from("e1");
    assert_eq!(unreported_step(&exited, &ran), Some(Step::Finish));
    assert_eq!(unreported_step(&exited, &ExecutionId::from("e2")), None);
    assert_eq!(unreported_step(&turn_ended(Some("e1")), &ran), None);
}

#[test]
fn an_exit_reads_the_session_it_ran_that_the_space_forgot() {
    let exited = Cause::Exited {
        execution: ExecutionId::from("e1"),
        ran: Some(Ran {
            agent: "claude".into(),
            session: AgentSessionId::from("s1"),
        }),
    };
    assert_eq!(unlisted_exit(&exited, &[]), Some(session("e1", false)));
    assert_eq!(unlisted_exit(&exited, &[session("e1", false)]), None);
    assert_eq!(unlisted_exit(&turn_ended(Some("e1")), &[]), None);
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
