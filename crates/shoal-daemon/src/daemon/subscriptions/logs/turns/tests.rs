use std::path::Path;

use shoal_protocol::{
    events::{AgentEvent, JournaledSpaceEvent},
    test_support,
    time::UnixTime,
    usage::{Tokens, Turn},
};

use super::*;

fn event(id: i64, space: &str, event: SpaceEvent) -> LogEntry {
    named_event(id, (space, space), event)
}

/// The event `id` of `space`, which the space's name then named.
fn named_event(id: i64, (space, name): (&str, &str), event: SpaceEvent) -> LogEntry {
    LogEntry::Event(Box::new(JournaledSpaceEvent {
        id: EventCursor::new(id),
        created_at: UnixTime::from_seconds(id),
        details: test_support::workspace_event(space, name, Path::new("/w"), event),
    }))
}

fn started(id: i64, space: &str, execution: Option<&str>) -> LogEntry {
    started_as(id, (space, space), execution)
}

fn started_as(id: i64, space: (&str, &str), execution: Option<&str>) -> LogEntry {
    let agent = AgentEvent {
        name: "claude".into(),
        execution_id: execution.map(ExecutionId::from),
        mode: None,
        exit_code: None,
        oom_kills: 0,
        source: None,
        cause: None,
    };
    let agent = Box::new(agent);
    named_event(id, space, SpaceEvent::AgentStarted { agent })
}

fn turn(id: i64) -> LogEntry {
    let first = FirstTurn {
        sequence: Sequence::new(id),
        at: UnixTime::from_seconds(id),
        turn: Turn {
            execution: ExecutionId::from("e1"),
            session: "s1".into(),
            number: 0,
            model: None,
            responses: 1,
            tokens: Tokens::default(),
            cache_hit: false,
            context: 0,
        },
    };
    entry(&SpaceId::from("w"), &SpaceName::from("w"), first)
}

#[test]
fn a_log_names_each_spaces_started_agents_by_the_entry_of_their_start() {
    let entries = [
        started(1, "a", Some("e1")),
        event(2, "a", SpaceEvent::Renamed),
        started(3, "b", Some("e2")),
        started(4, "a", None),
        started(5, "a", Some("e3")),
    ];
    let shown: Vec<_> = (starts(&entries).into_iter())
        .map(|(space, started)| {
            let agents: Vec<_> = (started.starts.iter())
                .map(|(execution, sequence)| format!("{execution}@{sequence}"))
                .collect();
            format!("{space}: {}", agents.join(" "))
        })
        .collect();
    assert_eq!(shown, ["a: e1@1 e3@5", "b: e2@3"]);
}

#[test]
fn each_start_keeps_the_name_the_space_had_then() {
    let entries = [
        started_as(1, ("a", "plan"), Some("e1")),
        named_event(2, ("a", "fix"), SpaceEvent::Renamed),
        started_as(3, ("a", "fix"), Some("e2")),
    ];
    let starts = starts(&entries);
    let names = starts
        .get(&SpaceId::from("a"))
        .map(|started| &started.names);
    let name = |execution: &str| {
        let name = names?.get(&ExecutionId::from(execution))?;
        Some(name.to_string())
    };
    assert_eq!(
        (name("e1"), name("e2")),
        (Some("plan".to_owned()), Some("fix".to_owned()))
    );
}

#[test]
fn a_turn_takes_its_place_among_the_entries_and_counts_toward_the_limit() {
    let entries = vec![
        event(1, "w", SpaceEvent::Renamed),
        started(2, "w", Some("e1")),
        event(9, "w", SpaceEvent::Renamed),
    ];
    let ids: Vec<i64> = (newest(entries, vec![turn(5)], 3).iter())
        .map(|entry| entry.id().id())
        .collect();
    assert_eq!(ids, [2, 5, 9]);
}
