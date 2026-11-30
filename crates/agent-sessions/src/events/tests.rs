use serde_json::json;

use super::{Event, EventKind, TokenUsage};

#[test]
fn an_event_is_its_file_and_time_beside_its_kind() {
    let call = Event {
        file: "s.jsonl".into(),
        timestamp: Some("2026-11-30T12:00:00Z".to_owned()),
        kind: EventKind::ToolCall {
            id: "c".to_owned(),
            name: "Bash".to_owned(),
            input: json!({"command": "ls"}),
        },
    };
    let usage = Event {
        file: "s.jsonl".into(),
        timestamp: None,
        kind: EventKind::Usage(TokenUsage {
            response: None,
            input: 3,
            cache_read: 2,
            cache_write: 1,
            output: 4,
            reasoning: 0,
        }),
    };

    let written = [&call, &usage].map(|event| serde_json::to_value(event).unwrap());

    assert_eq!(
        written,
        [
            json!({"file": "s.jsonl", "timestamp": "2026-11-30T12:00:00Z", "type": "tool_call",
                   "id": "c", "name": "Bash", "input": {"command": "ls"}}),
            json!({"file": "s.jsonl", "type": "usage", "input": 3, "cache_read": 2,
                   "cache_write": 1, "output": 4, "reasoning": 0}),
        ]
    );
    let read: Vec<Event> = written
        .iter()
        .map(|value| serde_json::from_value(value.clone()).unwrap())
        .collect();
    assert_eq!(read, [call, usage]);
}
