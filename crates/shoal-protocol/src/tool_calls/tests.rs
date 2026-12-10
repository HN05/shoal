use serde_json::json;

use super::*;

fn call(input: Option<serde_json::Value>) -> ToolCall {
    ToolCall {
        id: "call-7".into(),
        title: Some("List files".into()),
        kind: Some("execute".into()),
        input,
    }
}

#[test]
fn the_action_names_the_call_its_kind_input_and_id() {
    let action = call(Some(json!({"command": "ls"}))).action();
    assert_eq!(
        action,
        r#"run the tool call "List files" (execute) with {"command":"ls"}, call call-7"#
    );
}

#[test]
fn a_call_without_details_is_named_by_its_id() {
    let call = ToolCall {
        id: "call-8".into(),
        title: None,
        kind: None,
        input: None,
    };
    assert_eq!(call.action(), "run a tool call, call call-8");
}

#[test]
fn a_long_input_is_cut() {
    let action = call(Some(json!({"content": "é".repeat(2 * SHOWN_INPUT)}))).action();
    let input = (action.split_once(" with ").map(|(_, rest)| rest)).unwrap_or_default();
    let shown = input.trim_end_matches(", call call-7");
    assert_eq!(shown.chars().count(), SHOWN_INPUT + 1, "{shown}");
    assert!(shown.ends_with('…'), "{shown}");
}
