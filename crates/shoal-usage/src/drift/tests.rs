use std::collections::BTreeSet;

use agent_sessions::TokenUsage;

use super::*;

fn event(kind: EventKind) -> Event {
    Event {
        file: "session.jsonl".into(),
        offset: 0,
        timestamp: None,
        kind,
    }
}

fn text() -> Event {
    event(EventKind::AssistantText {
        text: "working".to_owned(),
    })
}

fn usage() -> Event {
    event(EventKind::Usage(TokenUsage {
        input: 5,
        output: 11,
        ..TokenUsage::default()
    }))
}

fn prompt() -> Event {
    event(EventKind::UserMessage {
        text: "go".to_owned(),
    })
}

fn gained(events: &[Event]) -> Gained {
    let mut pending = pending();
    pending.read(events);
    pending.take_all()
}

/// What a session whose main agent writes the events' file gained, before
/// any reading.
fn pending() -> Pending {
    Pending::new("session.jsonl".into())
}

/// `event` as its tool wrote it at `seconds`.
fn at(seconds: i64, event: Event) -> Event {
    Event {
        timestamp: UnixTime::from_seconds(seconds).utc_rfc3339(),
        ..event
    }
}

fn tool(name: &str, version: Option<&str>) -> Tool {
    Tool {
        name: name.to_owned(),
        version: version.map(str::to_owned),
    }
}

/// Judge each session in turn, as the store remembers the versions the user
/// was alerted of; the judgement of each.
fn judge_each(sessions: &[(Tool, Gained)]) -> Vec<Judged> {
    let mut alerted = BTreeSet::new();
    (sessions.iter())
        .map(|(tool, gained)| {
            let judged = judge(*gained, alerted.contains(&shown(tool)));
            if judged == (Judged::Unmetered { alert: true }) {
                alerted.insert(shown(tool));
            }
            judged
        })
        .collect()
}

#[test]
fn the_alert_fires_once_per_tool_version_for_sessions_without_usage() {
    let unmetered = gained(&[prompt(), text(), text()]);
    let sessions = [
        (tool("codex", Some("0.98.0")), unmetered),
        (tool("codex", Some("0.98.0")), unmetered),
        (tool("codex", Some("0.99.0")), unmetered),
        (tool("claude", None), unmetered),
        (tool("codex", Some("0.99.0")), unmetered),
    ];
    assert_eq!(
        judge_each(&sessions),
        [
            Judged::Unmetered { alert: true },
            Judged::Unmetered { alert: false },
            Judged::Unmetered { alert: true },
            Judged::Unmetered { alert: true },
            Judged::Unmetered { alert: false },
        ]
    );
}

#[test]
fn a_session_with_usage_fires_no_alert() {
    let sessions = [
        (tool("claude", None), gained(&[prompt(), text(), usage()])),
        (tool("claude", None), gained(&[prompt(), usage(), text()])),
    ];
    assert_eq!(judge_each(&sessions), [Judged::Metered, Judged::Metered]);
}

#[test]
fn a_session_without_assistant_messages_fires_no_alert() {
    assert_eq!(
        judge_each(&[(tool("claude", None), gained(&[prompt()]))]),
        [Judged::Metered]
    );
}

#[test]
fn a_tool_call_alone_is_an_assistant_message() {
    let call = event(EventKind::ToolCall {
        id: "call-1".to_owned(),
        name: "Bash".to_owned(),
        input: agent_sessions::Body::Inline {
            value: serde_json::Value::Null,
        },
    });
    assert_eq!(
        judge(gained(&[prompt(), call]), false),
        Judged::Unmetered { alert: true }
    );
}

#[test]
fn the_alert_names_the_tool_version_and_the_session() {
    let drift = Drift {
        tool: tool("codex", Some("0.98.0")),
        session: AgentSessionId::from("019a2b3c"),
        at: UnixTime::from_seconds(0),
    };
    let message = alert_of(&drift).message;
    assert!(
        message.contains("Session 019a2b3c of codex 0.98.0 gained"),
        "{message}"
    );
}

#[test]
fn a_turn_end_leaves_the_next_turns_signs_for_its_own_end() {
    let mut pending = pending();
    pending.read(&[at(10, prompt()), at(20, prompt()), at(21, text())]);
    let ended = UnixTime::from_seconds(15);
    assert_eq!(judge(pending.take_until(ended), false), Judged::Metered);
    pending.read(&[at(22, usage())]);
    let ended = UnixTime::from_seconds(30);
    assert_eq!(judge(pending.take_until(ended), false), Judged::Metered);
}

#[test]
fn a_turn_that_waits_waits_again_for_the_same_end() {
    let mut pending = pending();
    pending.read(&[at(10, prompt()), at(20, prompt()), at(21, text())]);
    let ended = UnixTime::from_seconds(15);
    let _first = pending.take_until(ended);
    assert_eq!(judge(pending.take_until(ended), false), Judged::Metered);
    pending.read(&[at(22, usage())]);
    let ended = UnixTime::from_seconds(30);
    assert_eq!(judge(pending.take_until(ended), false), Judged::Metered);
}

#[test]
fn a_later_turn_without_usage_is_judged_at_its_own_end() {
    let mut pending = pending();
    let events = [
        at(9, prompt()),
        at(10, text()),
        at(11, usage()),
        at(19, prompt()),
        at(20, text()),
    ];
    pending.read(&events);
    let first = pending.take_until(UnixTime::from_seconds(15));
    assert_eq!(judge(first, false), Judged::Metered);
    let second = pending.take_until(UnixTime::from_seconds(30));
    assert_eq!(judge(second, false), Judged::Unmetered { alert: true });
}

#[test]
fn usage_written_in_the_second_its_turn_ended_counts_for_that_turn() {
    let mut pending = pending();
    pending.read(&[at(9, prompt()), at(10, text()), at(11, usage())]);
    let judged = judge(pending.take_until(UnixTime::from_seconds(11)), false);
    assert_eq!(judged, Judged::Metered);
}

#[test]
fn a_subagents_messages_wait_for_no_turn_of_its_caller() {
    let mut pending = pending();
    let subagent = Event {
        file: "subagents/agent-a1.jsonl".into(),
        ..at(12, text())
    };
    pending.read(&[at(9, prompt()), at(10, prompt()), subagent]);
    let judged = judge(pending.take_until(UnixTime::from_seconds(15)), false);
    assert_eq!(judged, Judged::Metered);
}

#[test]
fn what_came_before_the_first_prompt_read_judges_nothing() {
    assert_eq!(judge(gained(&[text(), prompt()]), false), Judged::Metered);
}

#[test]
fn what_follows_a_judged_turn_before_the_next_prompt_judges_nothing() {
    let mut pending = pending();
    pending.read(&[at(9, prompt()), at(10, text()), at(11, usage())]);
    let first = pending.take_until(UnixTime::from_seconds(15));
    assert_eq!(judge(first, false), Judged::Metered);
    pending.read(&[at(16, text())]);
    let again = pending.take_until(UnixTime::from_seconds(15));
    assert_eq!(judge(again, false), Judged::Metered);
    pending.read(&[at(20, prompt()), at(21, text())]);
    let next = pending.take_until(UnixTime::from_seconds(30));
    assert_eq!(judge(next, false), Judged::Unmetered { alert: true });
}

mod properties;
