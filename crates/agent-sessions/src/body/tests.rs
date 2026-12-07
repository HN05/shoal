use std::path::Path;

use crate::{Body, ClaudeCode, Codex, EventKind, INLINE, Session, output_text};

/// The bodies of the calls and results `line` of `file` makes.
fn bodies(session: &mut Session, file: &str, line: &str) -> Vec<Body> {
    let events = session.read(Path::new(file), 0, format!("{line}\n").as_bytes());
    events
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::ToolCall { input, .. } => Some(input),
            EventKind::ToolResult { output, .. } => Some(output),
            _ => None,
        })
        .collect()
}

/// A result of Claude Code's whose content is `content`.
fn claude_result(content: &str) -> String {
    format!(
        r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"t","content":{content}}}]}}}}"#
    )
}

#[test]
fn a_large_output_comes_as_its_first_lines_and_its_range() {
    let text = "line of output\n".repeat(1000);
    let content = serde_json::to_string(&text).unwrap();
    let line = claude_result(&content);

    let [body] = bodies(&mut Session::new(ClaudeCode::default()), "t.jsonl", &line)
        .try_into()
        .unwrap();

    let Body::Preview { head, range } = body else {
        panic!("{body:?}");
    };
    let start = line.find(&content).unwrap() as u64;
    assert_eq!(range, start..start + content.len() as u64);
    assert!(
        head.len() <= INLINE && head.ends_with("line of output"),
        "{head}"
    );
    let fetched = &line.as_bytes()[range.start as usize..range.end as usize];
    assert_eq!(output_text(fetched), text);
}

#[test]
fn a_preview_decodes_escapes_and_never_splits_a_character() {
    let text = "é\"\\\u{1F600}\n".repeat(INLINE);
    let content = serde_json::to_string(&text).unwrap();

    let [body] = bodies(
        &mut Session::new(ClaudeCode::default()),
        "t.jsonl",
        &claude_result(&content),
    )
    .try_into()
    .unwrap();

    let Body::Preview { head, .. } = body else {
        panic!("{body:?}");
    };
    assert!(text.starts_with(&head) && !head.is_empty(), "{head}");
}

#[test]
fn a_large_result_s_blocks_preview_the_first_text() {
    let text = "block text\n".repeat(1000);
    let content = serde_json::json!([{"type": "image"}, {"type": "text", "text": text}]);

    let [body] = bodies(
        &mut Session::new(ClaudeCode::default()),
        "t.jsonl",
        &claude_result(&content.to_string()),
    )
    .try_into()
    .unwrap();

    let Body::Preview { head, .. } = body else {
        panic!("{body:?}");
    };
    assert!(head.starts_with("block text\nblock text"), "{head}");
}

#[test]
fn a_large_input_comes_as_a_preview_of_its_json() {
    let command = "x".repeat(2 * INLINE);
    let call = format!(
        r#"{{"type":"response_item","payload":{{"type":"function_call","call_id":"c","name":"exec","arguments":{}}}}}"#,
        serde_json::to_string(&format!(r#"{{"cmd":"{command}"}}"#)).unwrap()
    );
    let small = r#"{"type":"response_item","payload":{"type":"function_call","call_id":"c","name":"exec","arguments":"{\"cmd\":\"ls\"}"}}"#;

    let mut session = Session::new(Codex::default());
    let large = bodies(&mut session, "a.jsonl", &call);
    let small = bodies(&mut session, "b.jsonl", small);

    assert!(
        matches!(&large[..], [Body::Preview { head, .. }] if head.starts_with(r#"{"cmd":"xxx"#)),
        "{large:?}"
    );
    assert_eq!(
        small,
        [Body::Inline {
            value: serde_json::json!({"cmd": "ls"})
        }]
    );
}
