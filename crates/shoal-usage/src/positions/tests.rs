use super::*;

fn position(execution: &str, stage: Stage, to: u64) -> Position {
    let recorded = Recorded {
        to,
        unfinished: false,
        held: Vec::new(),
    };
    Position {
        space: SpaceId::from("space"),
        session: AgentSessionId::from("s1"),
        agent: Agent::from("claude"),
        execution: ExecutionId::from(execution),
        stage,
        files: BTreeMap::from([(PathBuf::from("main.jsonl"), recorded)]),
    }
}

#[test]
fn an_end_recorded_while_a_reading_ran_stays_for_the_next() {
    let ended = position("e1", Stage::Ended, 10);
    let read = position("e1", Stage::Reading, 40);
    assert_eq!(
        Position::after_reading(Some(&ended), read),
        position("e1", Stage::Ended, 40)
    );
}

#[test]
fn a_reading_that_finished_the_session_ends_it() {
    let ended = position("e1", Stage::Ended, 10);
    let read = position("e1", Stage::Finished, 40);
    assert_eq!(Position::after_reading(Some(&ended), read.clone()), read);
}

#[test]
fn an_execution_that_took_the_session_over_keeps_it() {
    let resumed = position("e2", Stage::Reading, 10);
    let read = position("e1", Stage::Reading, 40);
    assert_eq!(
        Position::after_reading(Some(&resumed), read),
        position("e2", Stage::Reading, 40)
    );
}

#[test]
fn an_end_keeps_what_the_readings_recorded() {
    let read = position("e1", Stage::Reading, 40);
    let ended = Position::after_end(
        Some(read),
        (&SpaceId::from("space"), &AgentSessionId::from("s1")),
        (&Agent::from("claude"), &ExecutionId::from("e1")),
    );
    assert_eq!(ended, position("e1", Stage::Ended, 40));
}

#[test]
fn a_report_of_a_new_session_or_execution_starts_its_reading() {
    let ended = (&SpaceId::from("space"), &AgentSessionId::from("s1"));
    let claude = Agent::from("claude");
    let new = Position::after_report(None, ended, (&claude, &ExecutionId::from("e1")));
    let expected = Position {
        files: BTreeMap::new(),
        ..position("e1", Stage::Reading, 0)
    };
    assert_eq!(new, Some(expected));
    let read = position("e1", Stage::Finished, 40);
    let repeated = Position::after_report(
        Some(read.clone()),
        ended,
        (&claude, &ExecutionId::from("e1")),
    );
    assert_eq!(repeated, None);
    let resumed = Position::after_report(Some(read), ended, (&claude, &ExecutionId::from("e2")));
    assert_eq!(resumed, Some(position("e2", Stage::Reading, 40)));
}

#[test]
fn a_finish_of_a_session_a_later_execution_resumed_comes_too_late() {
    let resumed = position("e2", Stage::Reading, 40);
    let finished = position("e1", Stage::Finished, 40);
    assert!(Position::superseded(Some(&resumed), &finished));
    let resumed_and_ended = position("e2", Stage::Ended, 40);
    assert!(Position::superseded(Some(&resumed_and_ended), &finished));
    let ended = position("e1", Stage::Ended, 40);
    assert!(!Position::superseded(Some(&ended), &finished));
    assert!(!Position::superseded(
        Some(&resumed),
        &position("e1", Stage::Reading, 40)
    ));
}
