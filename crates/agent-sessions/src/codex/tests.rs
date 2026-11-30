use crate::{Codex, test_support::read_whole};

const ROLLOUT: &[u8] = include_bytes!(
    "../../fixtures/codex/rollout-2026-09-27T16-49-27-01a0e357-a588-7ab1-a6f6-3736a0e056b6.jsonl"
);
/// A rollout of an earlier Codex, which reported the user's message
/// without an item.
const EARLIER: &[u8] = include_bytes!(
    "../../fixtures/codex/rollout-2026-09-23T17-10-15-01a0ced1-438f-7d13-a624-713c04501bc1.jsonl"
);

#[test]
fn rollout_makes_its_events() {
    let events = read_whole(Codex::default(), &[("r.jsonl", ROLLOUT)]);

    let expected = [
        "user: scrubbed text 23",
        "assistant: scrubbed text 25",
        "call call_hW0sCeB9yhJsIMtH7SooPtOJ exec: \"scrubbed input 27\"",
        "result call_hW0sCeB9yhJsIMtH7SooPtOJ: scrubbed text 37\nscrubbed text 38",
        "usage None: in 18622 read 0 written 0 out 106 reasoning 0",
        "thinking: ",
        "assistant: scrubbed text 41",
        "call call_wA0bSeUQUOx9BfPpJIgQAvC8 spawn_agent: {\"message\":\"scrubbed message\",\"task_name\":\"scrubbed task_name\"}",
        "subagent 01a0e35d-c777-72b2-a9a0-8cb81effbd96 by Some(\"call_wA0bSeUQUOx9BfPpJIgQAvC8\") named Some(\"/root/domain_docs\") in None",
        "result call_wA0bSeUQUOx9BfPpJIgQAvC8: scrubbed output 46",
        "thinking: scrubbed text 51",
    ]
    .map(|event| format!("r.jsonl: {event}"));
    assert_eq!(events, expected);
}

#[test]
fn an_earlier_rollout_tells_the_user_message_once() {
    let events = read_whole(Codex::default(), &[("e.jsonl", EARLIER)]);

    let expected = [
        "user: scrubbed message 45",
        "thinking: ",
        "assistant: scrubbed text 48",
        "usage None: in 10637 read 4864 written 0 out 112 reasoning 50",
    ]
    .map(|event| format!("e.jsonl: {event}"));
    assert_eq!(events, expected);
}

#[test]
fn usage_reported_again_with_the_same_total_is_told_once() {
    let report = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":5},"last_token_usage":{"input_tokens":5,"output_tokens":1}}}}"#;
    let lines = format!("{report}\n{report}\n");

    let events = read_whole(Codex::default(), &[("r.jsonl", lines.as_bytes())]);

    assert_eq!(
        events,
        ["r.jsonl: usage None: in 5 read 0 written 0 out 1 reasoning 0"]
    );
}

#[test]
fn unrecognised_records_are_other_and_errors_are_told() {
    let lines = concat!(
        r#"{"type":"new_record","payload":{}}"#,
        "\n",
        r#"{"type":"response_item","payload":{"type":"new_item"}}"#,
        "\n",
        r#"{"type":"event_msg","payload":{"type":"new_report"}}"#,
        "\n",
        r#"{"type":"event_msg","payload":{"type":"error","message":"stream disconnected"}}"#,
        "\n",
    );

    let events = read_whole(Codex::default(), &[("r.jsonl", lines.as_bytes())]);

    let expected = [
        "other: \"new_record\"",
        "other: \"response_item\"",
        "other: \"event_msg\"",
        "error: stream disconnected",
    ]
    .map(|event| format!("r.jsonl: {event}"));
    assert_eq!(events, expected);
}

#[test]
fn a_failed_call_reports_its_output_as_an_error() {
    let line = r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"c","output":{"content":"denied","success":false}}}"#;

    let events = read_whole(
        Codex::default(),
        &[("r.jsonl", format!("{line}\n").as_bytes())],
    );

    assert_eq!(events, ["r.jsonl: result c failed: denied"]);
}
