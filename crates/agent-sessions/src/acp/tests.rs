use std::path::Path;

use crate::{Acp, Body, EventKind, INLINE, Session, output_text, test_support::read_whole};

const SESSION: &[u8] = include_bytes!("../../fixtures/acp/ses_4f2a.jsonl");

#[test]
fn a_session_file_makes_its_events() {
    let events = read_whole(Acp::default(), &[("s.jsonl", SESSION)]);

    let expected = [
        "user: Fix the failing test",
        "thinking: The test reads a stale fixture.",
        "assistant: I'll run the tests first.",
        "call call_1 bash: {\"command\":\"cargo test\"}",
        "result call_1: test result: FAILED. 1 failed",
        "call call_2 Edit tests/fixture.json: {\"path\":\"tests/fixture.json\"}",
        "other: null",
        "result call_2 failed: The file is read-only",
        "other: \"diff\"",
        "assistant: The fixture is read-only.",
        "usage None by None at None: in 4800 read 3000 written 0 for 1h 0 out 400 reasoning 120",
        "user: Make it writable",
        "subagent ses_child by None named Some(\"Explore the fixtures\") in None",
        "other: null",
        "error: Internal error (error -32603)",
    ]
    .map(|event| format!("s.jsonl: {event}"));
    assert_eq!(events, expected);
}

/// A line of a session file: the update `update` of a tool call.
fn update(update: &str) -> String {
    format!(r#"{{"method":"session/update","params":{{"update":{update}}}}}"#) + "\n"
}

#[test]
fn a_reader_that_starts_past_a_calls_announcement_tells_only_its_result() {
    let ended = update(
        r#"{"sessionUpdate":"tool_call_update","toolCallId":"c","status":"completed","rawInput":{"a":1},"content":[{"type":"content","content":{"type":"text","text":"done"}}]}"#,
    );

    let events = read_whole(Acp::default(), &[("s.jsonl", ended.as_bytes())]);

    assert_eq!(events, ["s.jsonl: result c: done"]);
}

#[test]
fn a_call_that_ends_without_input_is_told_with_none() {
    let lines = [
        update(r#"{"sessionUpdate":"tool_call","toolCallId":"c","kind":"read"}"#),
        update(r#"{"sessionUpdate":"tool_call_update","toolCallId":"c","status":"completed"}"#),
    ]
    .concat();

    let events = read_whole(Acp::default(), &[("s.jsonl", lines.as_bytes())]);

    assert_eq!(
        events,
        ["s.jsonl: call c read: null", "s.jsonl: result c: null"]
    );
}

#[test]
fn a_large_output_comes_as_a_preview_of_its_text() {
    let text = "line\n".repeat(INLINE);
    let content =
        serde_json::json!([{"type": "content", "content": {"type": "text", "text": text}}]);
    let line = update(&format!(
        r#"{{"sessionUpdate":"tool_call_update","toolCallId":"c","status":"completed","content":{content}}}"#
    ));

    let events = Session::new(Acp::default()).read(Path::new("s.jsonl"), 0, line.as_bytes());

    let [event] = events.as_slice() else {
        panic!("one event: {events:?}");
    };
    let EventKind::ToolResult {
        output: Body::Preview { range, .. },
        ..
    } = &event.kind
    else {
        panic!("a preview: {event:?}");
    };
    let bytes = &line.as_bytes()[range.start as usize..range.end as usize];
    assert_eq!(output_text(bytes), text);
}

#[test]
fn an_output_given_before_the_update_that_ends_the_call_is_its_result() {
    let lines = [
        update(r#"{"sessionUpdate":"tool_call","toolCallId":"c","title":"bash","rawInput":{"a":1}}"#),
        update(
            r#"{"sessionUpdate":"tool_call_update","toolCallId":"c","content":[{"type":"content","content":{"type":"text","text":"ok"}}]}"#,
        ),
        update(r#"{"sessionUpdate":"tool_call_update","toolCallId":"c","status":"completed"}"#),
    ]
    .concat();

    let events = read_whole(Acp::default(), &[("s.jsonl", lines.as_bytes())]);

    assert_eq!(
        events,
        ["s.jsonl: call c bash: {\"a\":1}", "s.jsonl: result c: ok"]
    );
}

#[test]
fn several_text_blocks_too_large_together_come_as_a_preview_of_all_their_text() {
    let half = "line\n".repeat(INLINE / 8);
    let block = serde_json::json!({"type": "content", "content": {"type": "text", "text": half}});
    let content = serde_json::json!([block, block]);
    let line = update(&format!(
        r#"{{"sessionUpdate":"tool_call_update","toolCallId":"c","status":"completed","content":{content}}}"#
    ));

    let events = Session::new(Acp::default()).read(Path::new("s.jsonl"), 0, line.as_bytes());

    let [event] = events.as_slice() else {
        panic!("one event: {events:?}");
    };
    let EventKind::ToolResult {
        output: Body::Preview { range, .. },
        ..
    } = &event.kind
    else {
        panic!("a preview: {event:?}");
    };
    let bytes = &line.as_bytes()[range.start as usize..range.end as usize];
    assert_eq!(output_text(bytes), format!("{half}\n{half}"));
}

/// A line of a session file: the answer to a prompt that tells the session's
/// `input` and `output` tokens so far.
fn answer(input: u64, output: u64) -> String {
    format!(
        r#"{{"method":"session/prompt","result":{{"stopReason":"end_turn","usage":{{"totalTokens":{},"inputTokens":{input},"outputTokens":{output}}}}}}}"#,
        input + output
    ) + "\n"
}

#[test]
fn each_answer_tells_what_its_turn_added_to_the_sessions_tokens() {
    let lines = [answer(100, 10), answer(150, 25)].concat();

    let events = read_whole(Acp::default(), &[("s.jsonl", lines.as_bytes())]);

    let expected = [
        "usage None by None at None: in 100 read 0 written 0 for 1h 0 out 10 reasoning 0",
        "usage None by None at None: in 50 read 0 written 0 for 1h 0 out 15 reasoning 0",
    ]
    .map(|event| format!("s.jsonl: {event}"));
    assert_eq!(events, expected);
}

#[test]
fn an_answer_whose_counts_fell_tells_them_whole() {
    let lines = [answer(500, 40), answer(120, 8)].concat();

    let events = read_whole(Acp::default(), &[("s.jsonl", lines.as_bytes())]);

    assert_eq!(
        events.last().map(String::as_str),
        Some(
            "s.jsonl: usage None by None at None: in 120 read 0 written 0 for 1h 0 out 8 reasoning 0"
        )
    );
}
