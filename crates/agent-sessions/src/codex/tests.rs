use std::path::Path;

use crate::{Codex, EventKind, Session, test_support::read_whole};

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
        "usage Some(\"resp_05754cbead2c165f016ab92d2009dc87d28917db37ebc2655b\") by Some(\"gpt-6-astra\") at None: in 18622 read 0 written 0 for 1h 0 out 106 reasoning 0",
        "result call_hW0sCeB9yhJsIMtH7SooPtOJ: scrubbed text 37\nscrubbed text 38",
        "thinking: ",
        "assistant: scrubbed text 41",
        "call call_wA0bSeUQUOx9BfPpJIgQAvC8 spawn_agent: {\"task_name\":\"scrubbed task_name\",\"message\":\"scrubbed message\"}",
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
        "usage Some(\"resp_0d74f0a481138446016ab3ebd8850087d2b5fa7e133d72d439\") by Some(\"codex-auto-review\") at None: in 10637 read 4864 written 0 for 1h 0 out 112 reasoning 50",
    ]
    .map(|event| format!("e.jsonl: {event}"));
    assert_eq!(events, expected);
}

fn usage_record(response: &str, input: u64) -> String {
    format!(
        r#"{{"type":"token_usage_record","payload":{{"response_id":"{response}","usage":{{"input_tokens":{input},"output_tokens":1}}}}}}"#
    ) + "\n"
}

fn responses(rollout: &[u8]) -> Vec<String> {
    Session::new(Codex::default())
        .read(Path::new("r.jsonl"), 0, rollout)
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::Usage(usage) => Some(usage.response.unwrap_or_default()),
            _ => None,
        })
        .collect()
}

/// A fork's rollout as Codex writes it for a thread in its legacy history
/// mode: its own session record, then each of `parent`'s records again, at
/// the fork's time and without its ordinal.
fn copied_fork(parent: &[u8]) -> String {
    let fork = r#"{"timestamp":"2026-12-10T10:00:00.000Z","type":"session_meta","payload":{"id":"f","forked_from_id":"01a0e357-a588-7ab1-a6f6-3736a0e056b6"}}"#;
    let copies = parent
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let mut record: serde_json::Value = serde_json::from_slice(line).unwrap();
            let fields = record.as_object_mut().unwrap();
            fields.insert("timestamp".into(), "2026-12-10T10:00:00.001Z".into());
            fields.remove("ordinal");
            record.to_string() + "\n"
        });
    std::iter::once(format!("{fork}\n")).chain(copies).collect()
}

#[test]
fn a_fork_s_copied_usage_names_its_parent_s_responses_and_its_own_new_ones() {
    let fork = copied_fork(ROLLOUT) + &usage_record("resp_fork", 7);

    let parent = responses(ROLLOUT);

    assert!(!parent.is_empty(), "the parent tells its usage");
    assert_eq!(
        responses(fork.as_bytes()),
        [parent, vec!["resp_fork".to_owned()]].concat()
    );
}

#[test]
fn a_token_count_tells_nothing_its_usage_record_did_not() {
    let count = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":5},"last_token_usage":{"input_tokens":5,"output_tokens":1}}}}"#;
    let lines = format!("{}{count}\n{count}\n", usage_record("resp_a", 5));

    let events = read_whole(Codex::default(), &[("r.jsonl", lines.as_bytes())]);

    assert_eq!(
        events,
        [
            "r.jsonl: usage Some(\"resp_a\") by None at None: in 5 read 0 written 0 for 1h 0 out 1 reasoning 0"
        ]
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
fn usage_names_its_model_else_the_turns_and_the_threads_service_tier() {
    let context = |model: &str| {
        format!(r#"{{"type":"turn_context","payload":{{"turn_id":"t","model":"{model}"}}}}"#) + "\n"
    };
    let settings = r#"{"type":"event_msg","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6-sol","service_tier":"priority"}}}"#;
    let named = r#"{"type":"token_usage_record","payload":{"response_id":"d","model":"gpt-6-astra","usage":{"input_tokens":5}}}"#;
    let lines = [
        usage_record("a", 5),
        format!("{settings}\n"),
        context("gpt-6-sol"),
        usage_record("b", 5),
        context("gpt-6-luna"),
        usage_record("c", 5),
        format!("{named}\n"),
    ]
    .concat();

    let events = read_whole(Codex::default(), &[("r.jsonl", lines.as_bytes())]);

    assert_eq!(
        events,
        [
            "usage Some(\"a\") by None at None: in 5 read 0 written 0 for 1h 0 out 1 reasoning 0",
            "usage Some(\"b\") by Some(\"gpt-6-sol\") at Some(\"priority\"): in 5 read 0 written 0 for 1h 0 out 1 reasoning 0",
            "usage Some(\"c\") by Some(\"gpt-6-luna\") at Some(\"priority\"): in 5 read 0 written 0 for 1h 0 out 1 reasoning 0",
            "usage Some(\"d\") by Some(\"gpt-6-astra\") at Some(\"priority\"): in 5 read 0 written 0 for 1h 0 out 0 reasoning 0",
        ]
        .map(|event| format!("r.jsonl: {event}"))
    );
}

#[test]
fn usage_keeps_the_rollouts_version_across_reads_until_reset() {
    let mut session = Session::new(Codex::default());
    let file = Path::new("fork.jsonl");
    let meta = br#"{"type":"session_meta","payload":{"id":"f","cli_version":"0.155.1"}}
{"type":"session_meta","payload":{"id":"p","cli_version":"0.154.0"}}
"#;
    session.read(file, 0, meta);
    let report = usage_record("r1", 5);
    let mut version = |file, from| {
        let events = session.read(file, from, report.as_bytes());
        let EventKind::Usage(usage) = &events[0].kind else {
            panic!("{events:?}");
        };
        usage.tool_version.clone()
    };
    assert_eq!(version(Path::new("child.jsonl"), 0), None);
    assert_eq!(version(file, meta.len() as u64).as_deref(), Some("0.155.1"));
    assert_eq!(version(file, 0), None);
}
