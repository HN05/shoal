use crate::{ClaudeCode, test_support::read_whole};

const TRANSCRIPT: &[u8] = include_bytes!("../../fixtures/claude/session.jsonl");
const SUBAGENT: &[u8] =
    include_bytes!("../../fixtures/claude/session/subagents/agent-a4231b5d34d3f9ed7.jsonl");
const DESCRIPTION: &[u8] =
    include_bytes!("../../fixtures/claude/session/subagents/agent-a4231b5d34d3f9ed7.meta.json");

const TRANSCRIPT_FILE: &str = "p/session.jsonl";
const SUBAGENT_FILE: &str = "p/session/subagents/agent-a4231b5d34d3f9ed7.jsonl";
const DESCRIPTION_FILE: &str = "p/session/subagents/agent-a4231b5d34d3f9ed7.meta.json";

#[test]
fn transcript_makes_its_events() {
    let events = read_whole(ClaudeCode::default(), &[(TRANSCRIPT_FILE, TRANSCRIPT)]);

    let expected = [
        "user: scrubbed content 1",
        "thinking: ",
        "usage Some(\"msg_011CgidnWSWEhnLYBNNMimg5\") by Some(\"claude-opus-5-5\") at Some(\"standard\"): in 32232 read 0 written 32230 for 1h 0 out 174 reasoning 17",
        "call toolu_01PKbyUe1opbDohnPZ7p92X4 Bash: {\"command\":\"scrubbed command 43\",\"description\":\"scrubbed description 44\"}",
        "result toolu_01PKbyUe1opbDohnPZ7p92X4: scrubbed content 56",
        "thinking: ",
        "usage Some(\"msg_011Cgidq9orsj3EWvvpyUMbR\") by Some(\"claude-opus-5-5\") at Some(\"standard\"): in 45433 read 41164 written 4267 for 1h 0 out 292 reasoning 74",
        "assistant: scrubbed text 89",
        "call toolu_015yz8XHVx9vCQWEWiHVjWBj Bash: {\"command\":\"scrubbed command 98\",\"description\":\"scrubbed description 99\"}",
        "result toolu_015yz8XHVx9vCQWEWiHVjWBj: scrubbed content 111",
        "call toolu_01L3ugB86skjBLwoLkJ5JeY2 Bash: {\"command\":\"scrubbed command 134\",\"description\":\"scrubbed description 135\"}",
        "usage Some(\"msg_011CgiehkVpbCoaaGpmWVh36\") by Some(\"claude-opus-5-5\") at Some(\"standard\"): in 56963 read 56195 written 766 for 1h 0 out 279 reasoning 0",
        "result toolu_01L3ugB86skjBLwoLkJ5JeY2 failed: scrubbed content 146",
        "user: scrubbed content 178",
        "call toolu_0177nBnMJvDiFaGae8c3Umxi Agent: {\"description\":\"scrubbed description 183\",\"prompt\":\"scrubbed prompt 185\",\"subagent_type\":\"scrubbed subagent_type 184\"}",
        "usage Some(\"msg_011Cgif6mF7NctWQ21yw6XQj\") by Some(\"claude-opus-5-5\") at Some(\"standard\"): in 82243 read 81263 written 976 for 1h 0 out 805 reasoning 249",
        "call toolu_01N8Jz7tVaiteKUAXdLaqHnb Bash: {\"command\":\"scrubbed command 197\",\"description\":\"scrubbed description 198\"}",
        "result toolu_0177nBnMJvDiFaGae8c3Umxi: scrubbed text 209",
        "subagent a4231b5d34d3f9ed7 by Some(\"toolu_0177nBnMJvDiFaGae8c3Umxi\") named Some(\"scrubbed description 210\") in Some(\"p/session/subagents/agent-a4231b5d34d3f9ed7.jsonl\")",
        "error: scrubbed text 236",
    ]
    .map(|event| format!("{TRANSCRIPT_FILE}: {event}"));
    assert_eq!(events, expected);
}

#[test]
fn a_description_tells_its_subagent_and_the_file_of_its_transcript() {
    let events = read_whole(
        ClaudeCode::default(),
        &[(DESCRIPTION_FILE, DESCRIPTION), (SUBAGENT_FILE, SUBAGENT)],
    );

    assert_eq!(
        events.first().map(String::as_str),
        Some(
            "p/session/subagents/agent-a4231b5d34d3f9ed7.meta.json: subagent a4231b5d34d3f9ed7 \
             by Some(\"toolu_0177nBnMJvDiFaGae8c3Umxi\") named Some(\"scrubbed description\") \
             in Some(\"p/session/subagents/agent-a4231b5d34d3f9ed7.jsonl\") described"
        )
    );
    let from_transcript = events[1..]
        .iter()
        .all(|event| event.starts_with(SUBAGENT_FILE));
    assert!(from_transcript, "{events:#?}");
    assert!(
        events.contains(&format!("{SUBAGENT_FILE}: user: scrubbed content 1")),
        "{events:#?}"
    );
}

#[test]
fn a_described_subagent_is_told_once() {
    let events = read_whole(
        ClaudeCode::default(),
        &[
            (DESCRIPTION_FILE, DESCRIPTION),
            (TRANSCRIPT_FILE, TRANSCRIPT),
        ],
    );

    let told: Vec<_> = subagents(&events).collect();
    assert_eq!(told.len(), 1, "{told:#?}");
    assert!(told[0].starts_with(DESCRIPTION_FILE), "{told:#?}");
}

#[test]
fn a_description_corrects_the_transcript_a_result_implied() {
    let result = concat!(
        r#"{"type":"user","toolUseResult":{"agentId":"a1","description":"Review"},"#,
        r#""message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"ok"}]}}"#,
        "\n",
    );
    let description = "p/session/subagents/workflows/w/agent-a1.meta.json";

    let events = read_whole(
        ClaudeCode::default(),
        &[
            (TRANSCRIPT_FILE, result.as_bytes()),
            (
                description,
                br#"{"toolUseId":"toolu_1","description":"Review"}"#,
            ),
        ],
    );

    let told: Vec<_> = subagents(&events).collect();
    assert_eq!(
        told,
        [
            "p/session.jsonl: subagent a1 by Some(\"toolu_1\") named Some(\"Review\") \
             in Some(\"p/session/subagents/agent-a1.jsonl\")",
            "p/session/subagents/workflows/w/agent-a1.meta.json: subagent a1 by \
             Some(\"toolu_1\") named Some(\"Review\") \
             in Some(\"p/session/subagents/workflows/w/agent-a1.jsonl\") described",
        ]
    );
}

fn subagents(events: &[String]) -> impl Iterator<Item = &str> {
    events
        .iter()
        .map(String::as_str)
        .filter(|event| event.contains(": subagent "))
}

#[test]
fn unrecognised_records_and_blocks_are_other() {
    let lines = concat!(
        r#"{"type":"brand-new","timestamp":"t"}"#,
        "\n",
        r#"{"type":"assistant","message":{"id":"m","content":[{"type":"new_block"},{"type":"text","text":"hi"}]}}"#,
        "\n",
        r#"{"type":"user","message":{"content":[{"type":"new_block"}]}}"#,
        "\n",
        r#"{"type":"system","subtype":"new_subtype"}"#,
        "\n",
    );

    let events = read_whole(ClaudeCode::default(), &[("t.jsonl", lines.as_bytes())]);

    let expected = [
        "other: \"brand-new\"",
        "other: \"new_block\"",
        "assistant: hi",
        "other: \"new_block\"",
        "other: \"system\"",
    ]
    .map(|event| format!("t.jsonl: {event}"));
    assert_eq!(events, expected);
}

#[test]
fn a_failed_request_is_an_error_with_the_api_message() {
    let line = r#"{"type":"system","subtype":"api_error","level":"error","error":{"status":529,"error":{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}}}"#;

    let events = read_whole(
        ClaudeCode::default(),
        &[("t.jsonl", format!("{line}\n").as_bytes())],
    );

    assert_eq!(events, ["t.jsonl: error: Overloaded"]);
}

#[test]
fn messages_claude_code_adds_make_none() {
    let lines = concat!(
        r#"{"type":"assistant","message":{"id":"m","model":"<synthetic>","content":[{"type":"text","text":"No response requested."}],"usage":{"input_tokens":0}}}"#,
        "\n",
        r#"{"type":"user","isMeta":true,"message":{"content":"Caveat"}}"#,
        "\n",
        r#"{"type":"user","isCompactSummary":true,"message":{"content":"Summary"}}"#,
        "\n",
    );

    let events = read_whole(ClaudeCode::default(), &[("t.jsonl", lines.as_bytes())]);

    assert_eq!(events, Vec::<String>::new());
}

#[test]
fn a_workflow_subagent_is_described_beside_its_transcript() {
    let file = "p/session/subagents/workflows/w/agent-a1.meta.json";
    let description = br#"{"toolUseId":"toolu_1","description":"Review"}"#;

    let events = read_whole(ClaudeCode::default(), &[(file, description)]);

    assert_eq!(
        events,
        [format!(
            "{file}: subagent a1 by Some(\"toolu_1\") named Some(\"Review\") \
             in Some(\"p/session/subagents/workflows/w/agent-a1.jsonl\") described"
        )]
    );
}

#[test]
fn a_result_keeps_the_blocks_it_does_not_recognise() {
    let line = concat!(
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t","#,
        r#""content":[{"type":"text","text":"done"},{"type":"image"},{"type":"new_block"}]}]}}"#,
        "\n",
    );

    let events = read_whole(ClaudeCode::default(), &[("t.jsonl", line.as_bytes())]);

    assert_eq!(
        events,
        ["t.jsonl: result t: done", "t.jsonl: other: \"new_block\""]
    );
}

#[test]
fn usage_splits_cache_writes_by_lifetime_and_names_the_model_and_tier() {
    let line = r#"{"type":"assistant","message":{"id":"m","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":2,"cache_creation_input_tokens":400,"cache_read_input_tokens":10,"output_tokens":5,"service_tier":"priority","cache_creation":{"ephemeral_5m_input_tokens":100,"ephemeral_1h_input_tokens":300}}}}"#;

    let events = read_whole(
        ClaudeCode::default(),
        &[("t.jsonl", format!("{line}\n").as_bytes())],
    );

    assert_eq!(
        events,
        [
            "t.jsonl: usage Some(\"m\") by Some(\"claude-opus-5-5\") at Some(\"priority\"): in 412 read 10 written 400 for 1h 300 out 5 reasoning 0"
        ]
    );
}
