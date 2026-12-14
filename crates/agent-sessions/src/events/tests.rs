use serde_json::json;

use super::{Event, EventKind, TokenUsage};
use crate::Body;

#[test]
fn an_event_is_its_file_offset_and_time_beside_its_kind() {
    let call = Event {
        file: "s.jsonl".into(),
        offset: 0,
        timestamp: Some("2026-11-30T12:00:00Z".to_owned()),
        kind: EventKind::ToolCall {
            id: "c".to_owned(),
            name: "Bash".to_owned(),
            input: Body::Inline {
                value: json!({"command": "ls"}),
            },
        },
    };
    let usage = Event {
        file: "s.jsonl".into(),
        offset: 120,
        timestamp: None,
        kind: EventKind::Usage(TokenUsage {
            response: None,
            tool_version: Some("2.3.1".to_owned()),
            model: Some("claude-opus-5-5".to_owned()),
            service_tier: Some("standard".to_owned()),
            input: 3,
            cache_read: 2,
            cache_write: 1,
            cache_write_1h: 1,
            output: 4,
            reasoning: 0,
        }),
    };

    let written = [&call, &usage].map(|event| serde_json::to_value(event).unwrap());

    assert_eq!(
        written,
        [
            json!({"file": "s.jsonl", "offset": 0, "timestamp": "2026-11-30T12:00:00Z", "type": "tool_call",
                   "id": "c", "name": "Bash", "input": {"body": "inline", "value": {"command": "ls"}}}),
            json!({"file": "s.jsonl", "offset": 120, "type": "usage", "tool_version": "2.3.1",
                   "model": "claude-opus-5-5", "service_tier": "standard", "input": 3, "cache_read": 2,
                   "cache_write": 1, "cache_write_1h": 1, "output": 4, "reasoning": 0}),
        ]
    );
    let read: Vec<Event> = written
        .iter()
        .map(|value| serde_json::from_value(value.clone()).unwrap())
        .collect();
    assert_eq!(read, [call, usage]);
}

#[test]
fn a_subagents_event_reads_back_with_its_transcript_beside_the_events_file() {
    let event = Event {
        file: "s.jsonl".into(),
        offset: 0,
        timestamp: None,
        kind: EventKind::Subagent {
            id: "a".to_owned(),
            tool_call: Some("c".to_owned()),
            name: Some("Find callers".to_owned()),
            transcript: Some("agent-a.jsonl".into()),
            described: true,
        },
    };
    let sent = serde_json::to_string(&event).unwrap();
    assert_eq!(
        serde_json::from_str::<Event>(&sent).unwrap(),
        event,
        "{sent}"
    );
}
