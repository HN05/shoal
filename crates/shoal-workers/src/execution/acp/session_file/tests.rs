use serde_json::json;

use super::*;

fn chunk(update: &str, message: Option<&str>, text: &str) -> Value {
    json!({"method": "session/update", "params": {"update": {
        "sessionUpdate": update, "messageId": message,
        "content": {"type": "text", "text": text}}}})
}

fn tool_call() -> Value {
    json!({"method": "session/update", "params": {"update": {
        "sessionUpdate": "tool_call", "toolCallId": "c"}}})
}

/// The text of each of `lines`, or its update where it has none.
fn told(lines: &[Value]) -> Vec<String> {
    let update = |line: &Value| line["params"]["update"].clone();
    (lines.iter())
        .map(|line| match update(line)["content"]["text"].as_str() {
            Some(text) => text.to_owned(),
            None => update(line)["sessionUpdate"].to_string(),
        })
        .collect()
}

#[test]
fn a_messages_chunks_make_one_line_once_another_message_comes() {
    let mut lines = Lines::default();
    let mut whole = Vec::new();
    for line in [
        chunk("agent_thought_chunk", None, "Look "),
        chunk("agent_thought_chunk", None, "first."),
        chunk("agent_message_chunk", None, "Fixed "),
        chunk("agent_message_chunk", None, "it."),
        tool_call(),
    ] {
        whole.extend(lines.take(line));
    }

    assert_eq!(told(&whole), ["Look first.", "Fixed it.", "\"tool_call\""]);
}

#[test]
fn chunks_of_another_message_id_start_another_line() {
    let mut lines = Lines::default();
    let mut whole = lines.take(chunk("agent_message_chunk", Some("m1"), "One."));
    whole.extend(lines.take(chunk("agent_message_chunk", Some("m2"), "Two.")));
    whole.extend(lines.finish());

    assert_eq!(told(&whole), ["One.", "Two."]);
}

#[test]
fn lines_wait_for_the_session_that_names_the_file() {
    let directory = tempfile::tempdir().unwrap();
    let sessions = directory.path().join("sessions");
    let mut file = SessionFile::new(&sessions);
    file.record(tool_call());
    file.record(chunk("agent_message_chunk", None, "Done."));
    file.open(Some("ses_1"));
    file.finish();

    let text = std::fs::read_to_string(sessions.join("ses_1.jsonl")).unwrap();
    let lines: Vec<Value> = (text.lines())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(told(&lines), ["\"tool_call\"", "Done."], "{text}");
}
