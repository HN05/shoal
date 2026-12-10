use std::path::PathBuf;

use super::*;

fn lines(kind: EventKind) -> Vec<String> {
    let event = Event {
        file: PathBuf::from("s/ses_1.jsonl"),
        offset: 0,
        timestamp: None,
        kind,
    };
    event_lines(&event, Palette::stdout(true))
}

fn inline(text: &str) -> Body {
    Body::Inline {
        value: serde_json::Value::String(text.into()),
    }
}

#[test]
fn a_message_shows_every_line_under_its_label() {
    let text = (1..=10)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");

    let shown = lines(EventKind::AssistantText { text });

    assert_eq!(shown.len(), 10, "{shown:?}");
    assert_eq!(shown[0], "Agent: line 1");
    assert_eq!(shown[9], "  line 10");
}

#[test]
fn a_result_shows_its_first_lines_and_how_many_more_it_has() {
    let output = (1..=10)
        .map(|n| format!("out {n}"))
        .collect::<Vec<_>>()
        .join("\n");

    let shown = lines(EventKind::ToolResult {
        id: "c".into(),
        output: inline(&output),
        is_error: false,
    });

    let expected = [
        "Result: out 1",
        "  out 2",
        "  out 3",
        "  out 4",
        "  out 5",
        "  out 6",
        "  … 4 more lines",
    ];
    assert_eq!(shown, expected);
}

#[test]
fn a_call_shows_its_tools_name_and_input_and_a_failed_result_says_so() {
    let call = lines(EventKind::ToolCall {
        id: "c".into(),
        name: "bash".into(),
        input: Body::Inline {
            value: serde_json::json!({"command": "cargo test"}),
        },
    });
    let failed = lines(EventKind::ToolResult {
        id: "c".into(),
        output: inline("read-only"),
        is_error: true,
    });

    assert_eq!(call, [r#"Tool bash: {"command":"cargo test"}"#]);
    assert_eq!(failed, ["Failed: read-only"]);
}

#[test]
fn usage_and_unrecognised_records_show_nothing() {
    let usage = lines(EventKind::Usage(Default::default()));
    let other = lines(EventKind::Other {
        record: serde_json::json!({}),
    });

    assert_eq!((usage, other), (Vec::new(), Vec::new()));
}
