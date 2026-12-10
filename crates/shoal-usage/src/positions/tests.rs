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
fn an_end_of_an_earlier_execution_leaves_a_resumed_reading_alone() {
    let ended = position("e1", Stage::Ended, 10);
    let read = position("e2", Stage::Reading, 40);
    assert_eq!(Position::after_reading(Some(&ended), read.clone()), read);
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
