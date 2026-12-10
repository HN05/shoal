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
        "usage None by Some(\"gpt-6-astra\") at None: in 18622 read 0 written 0 for 1h 0 out 106 reasoning 0",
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
        "usage None by Some(\"codex-auto-review\") at None: in 10637 read 4864 written 0 for 1h 0 out 112 reasoning 50",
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
        ["r.jsonl: usage None by None at None: in 5 read 0 written 0 for 1h 0 out 1 reasoning 0"]
    );
}

#[test]
fn unrecognised_records_are_other() {
    let lines = concat!(
        r#"{"type":"new_record","payload":{}}"#,
        "\n",
        r#"{"type":"response_item","payload":{"type":"new_item"}}"#,
        "\n",
        r#"{"type":"event_msg","payload":{"type":"new_report"}}"#,
        "\n",
    );

    let events = read_whole(Codex::default(), &[("r.jsonl", lines.as_bytes())]);

    let expected = [
        "other: \"new_record\"",
        "other: \"response_item\"",
        "other: \"event_msg\"",
    ]
    .map(|event| format!("r.jsonl: {event}"));
    assert_eq!(events, expected);
}

#[test]
fn a_legacy_rollout_reports_the_subagents_it_starts() {
    let lines = concat!(
        r#"{"type":"event_msg","payload":{"type":"sub_agent_activity","event_id":"e","agent_thread_id":"t","agent_path":"/root/docs","kind":"started"}}"#,
        "\n",
        r#"{"type":"event_msg","payload":{"type":"sub_agent_activity","event_id":"f","agent_thread_id":"t","agent_path":"/root/docs","kind":"interacted"}}"#,
        "\n",
    );

    let events = read_whole(Codex::default(), &[("r.jsonl", lines.as_bytes())]);

    assert_eq!(
        events,
        ["r.jsonl: subagent t by None named Some(\"/root/docs\") in None"]
    );
}

#[test]
fn tool_searches_and_image_generations_are_tool_calls() {
    let lines = concat!(
        r#"{"type":"response_item","payload":{"type":"tool_search_call","call_id":"s","execution":"client","arguments":{"query":"files"}}}"#,
        "\n",
        r#"{"type":"response_item","payload":{"type":"tool_search_output","call_id":"s","status":"completed","execution":"client","tools":["read"]}}"#,
        "\n",
        r#"{"type":"response_item","payload":{"type":"image_generation_call","id":"ig","status":"completed","revised_prompt":"a cat","result":"aGk="}}"#,
        "\n",
    );

    let events = read_whole(Codex::default(), &[("r.jsonl", lines.as_bytes())]);

    let expected = [
        "call s tool_search: {\"query\":\"files\"}",
        "result s: [\"read\"]",
        "call ig image_generation: \"a cat\"",
    ]
    .map(|event| format!("r.jsonl: {event}"));
    assert_eq!(events, expected);
}

#[test]
fn an_unrecognised_completed_item_is_other() {
    let lines = concat!(
        r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"Plan","text":"Steps"}}}"#,
        "\n",
        r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution"}}}"#,
        "\n",
    );

    let events = read_whole(Codex::default(), &[("r.jsonl", lines.as_bytes())]);

    assert_eq!(events, ["r.jsonl: other: \"event_msg\""]);
}

#[test]
fn a_message_keeps_the_blocks_it_does_not_recognise() {
    let line = concat!(
        r#"{"type":"response_item","payload":{"type":"message","role":"assistant","#,
        r#""content":[{"type":"output_text","text":"hi"},{"type":"refusal","refusal":"no"}]}}"#,
        "\n",
    );

    let events = read_whole(Codex::default(), &[("r.jsonl", line.as_bytes())]);

    assert_eq!(
        events,
        ["r.jsonl: assistant: hi", "r.jsonl: other: \"refusal\""]
    );
}

#[test]
fn usage_names_the_turns_model_and_the_threads_service_tier() {
    let context = |model: &str| {
        format!(r#"{{"type":"turn_context","payload":{{"turn_id":"t","model":"{model}"}}}}"#)
    };
    let settings = r#"{"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6-sol","service_tier":"priority"}}}"#;
    let usage = |total: u64| {
        format!(
            r#"{{"type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":{total}}},"last_token_usage":{{"input_tokens":5}}}}}}}}"#
        )
    };
    let lines = [
        usage(5),
        settings.to_owned(),
        context("gpt-6-sol"),
        usage(10),
        context("gpt-6-luna"),
        usage(15),
    ]
    .map(|line| line + "\n")
    .concat();

    let events = read_whole(Codex::default(), &[("r.jsonl", lines.as_bytes())]);

    assert_eq!(
        events,
        [
            "usage None by None at None: in 5 read 0 written 0 for 1h 0 out 0 reasoning 0",
            "usage None by Some(\"gpt-6-sol\") at Some(\"priority\"): in 5 read 0 written 0 for 1h 0 out 0 reasoning 0",
            "usage None by Some(\"gpt-6-luna\") at Some(\"priority\"): in 5 read 0 written 0 for 1h 0 out 0 reasoning 0",
        ]
        .map(|event| format!("r.jsonl: {event}"))
    );
}
