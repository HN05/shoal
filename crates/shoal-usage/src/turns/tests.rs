use super::*;
use crate::record::tests::samples;

fn tokens(uncached: u64, cache_read: u64, cache_write: u64, output: u64) -> Tokens {
    Tokens {
        uncached,
        cache_read,
        cache_write_5m: cache_write,
        output,
        ..Tokens::default()
    }
}

/// A record of the response `sequence` of `execution`'s session `s1`,
/// which `agent` made in `turn`.
fn record(sequence: i64, execution: &str, agent: Agent, turn: u32, tokens: Tokens) -> Recorded {
    Recorded {
        sequence: Sequence::new(sequence),
        at: UnixTime::from_seconds(sequence),
        usage: Usage {
            execution: ExecutionId::from(execution),
            session: AgentSessionId::from("s1"),
            agent,
            turn: Some(turn),
            model: Some(format!("model-{sequence}")),
            tokens,
            ..samples()[0].clone()
        },
    }
}

fn subagent() -> Agent {
    Agent::Subagent {
        id: Some("a1".to_owned()),
    }
}

fn executions(names: &[&str]) -> HashSet<ExecutionId> {
    names.iter().copied().map(ExecutionId::from).collect()
}

#[test]
fn a_turn_sums_its_responses_and_its_subagents() {
    let records = [
        record(1, "e1", Agent::Main, 2, tokens(1, 0, 0, 1)),
        record(2, "e1", Agent::Main, 3, tokens(10, 0, 500, 20)),
        record(3, "e1", subagent(), 3, tokens(5, 100, 0, 7)),
        record(4, "e1", Agent::Main, 3, tokens(2, 510, 30, 40)),
    ];
    let turn = latest(&records);
    let expected = Turn {
        execution: ExecutionId::from("e1"),
        session: AgentSessionId::from("s1"),
        number: 3,
        model: Some("model-2".to_owned()),
        responses: 3,
        tokens: tokens(17, 610, 530, 67),
        cache_hit: false,
        context: 2 + 510 + 30 + 40,
    };
    assert_eq!(turn, Some(expected));
}

#[test]
fn a_turn_whose_first_request_read_the_cache_hit_it() {
    let records = [record(1, "e1", Agent::Main, 0, tokens(3, 900, 10, 5))];
    assert_eq!(latest(&records).map(|turn| turn.cache_hit), Some(true));
}

#[test]
fn the_latest_turn_is_the_newest_main_agents_not_a_late_subagents() {
    let records = [
        record(1, "e1", Agent::Main, 4, tokens(1, 0, 0, 1)),
        record(2, "e1", Agent::Main, 5, tokens(1, 0, 0, 1)),
        record(3, "e1", subagent(), 4, tokens(1, 0, 0, 1)),
    ];
    assert_eq!(latest(&records).map(|turn| turn.number), Some(5));
}

#[test]
fn records_of_subagents_alone_make_no_turn() {
    let records = [record(1, "e1", subagent(), 4, tokens(1, 0, 0, 1))];
    assert_eq!(latest(&records), None);
}

#[test]
fn each_execution_shows_its_own_first_turn() {
    let records = [
        record(1, "e1", Agent::Main, 7, tokens(1, 0, 0, 1)),
        record(2, "e1", Agent::Main, 8, tokens(1, 0, 0, 1)),
        record(3, "e2", subagent(), 8, tokens(4, 0, 0, 1)),
        record(4, "e2", Agent::Main, 8, tokens(2, 0, 0, 1)),
        record(5, "e2", Agent::Main, 9, tokens(1, 0, 0, 1)),
    ];
    let firsts = first_turns(&records, &executions(&["e1", "e2"]));
    let shown = |execution: &str| {
        let first = firsts.get(&ExecutionId::from(execution))?;
        Some((
            first.sequence.get(),
            first.turn.number,
            first.turn.responses,
        ))
    };
    assert_eq!(
        (shown("e1"), shown("e2")),
        (Some((1, 7, 1)), Some((3, 8, 2)))
    );
}

#[test]
fn an_execution_without_records_has_no_first_turn() {
    let records = [record(1, "e1", Agent::Main, 0, tokens(1, 0, 0, 1))];
    let firsts = first_turns(&records, &executions(&["e2"]));
    assert!(firsts.is_empty(), "{firsts:?}");
}

#[test]
fn a_first_turn_is_whole_once_a_later_turn_follows_it() {
    let first = [record(1, "e1", Agent::Main, 0, tokens(1, 0, 0, 1))];
    let wanted = executions(&["e1"]);
    assert!(!hold_first_turns(&first, &wanted));
    let later = [
        first[0].clone(),
        record(2, "e1", Agent::Main, 1, tokens(1, 0, 0, 1)),
    ];
    assert!(hold_first_turns(&later, &wanted));
}
