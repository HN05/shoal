use serde_json::json;

use super::*;

#[test]
fn the_action_names_the_call_its_kind_input_id_and_session() {
    let input = json!({"command": "ls"});
    let call = ToolCall::new(
        "call-7",
        "s1",
        Some("List files"),
        Some("execute"),
        Some(&input),
    );
    assert_eq!(
        call.action(),
        r#"run the tool call "List files" (execute) with {"command":"ls"}, call call-7 of session s1"#
    );
}

#[test]
fn a_call_without_details_is_named_by_its_id_and_session() {
    let call = ToolCall::new("call-8", "s1", None, None, None);
    assert_eq!(call.action(), "run a tool call, call call-8 of session s1");
}

#[test]
fn a_long_input_and_title_are_cut() {
    let input = json!({"content": "é".repeat(2 * KEPT_INPUT)});
    let title = "t".repeat(2 * KEPT_NAME);
    let call = ToolCall::new("call-9", "s1", Some(&title), None, Some(&input));
    let input = call.input.unwrap_or_default();
    assert_eq!(input.chars().count(), KEPT_INPUT + 1, "{input}");
    assert!(input.ends_with('…'), "{input}");
    let title = call.title.unwrap_or_default();
    assert_eq!(title.chars().count(), KEPT_NAME + 1, "{title}");
}

#[test]
fn long_ids_that_share_their_start_stay_apart() {
    let start = "c".repeat(2 * KEPT_NAME);
    let first = ToolCall::new(&format!("{start}1"), "s1", None, None, None);
    let second = ToolCall::new(&format!("{start}2"), "s1", None, None, None);
    assert_ne!(first.action(), second.action());
    assert!(first.id.chars().count() < 2 * KEPT_NAME, "{}", first.id);
}
