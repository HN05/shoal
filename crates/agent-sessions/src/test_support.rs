use std::path::Path;

use crate::{Body, Event, EventKind, Session, Tool};

pub(crate) fn read_whole(tool: impl Tool + 'static, files: &[(&str, &[u8])]) -> Vec<String> {
    let mut session = Session::new(tool);
    files
        .iter()
        .flat_map(|(file, bytes)| session.read(Path::new(file), 0, bytes))
        .map(|event| summary(&event))
        .collect()
}

pub(crate) fn summary(event: &Event) -> String {
    let file = event.file.display();
    let kind = match &event.kind {
        EventKind::UserMessage { text } => format!("user: {text}"),
        EventKind::AssistantText { text } => format!("assistant: {text}"),
        EventKind::Thinking { text } => format!("thinking: {text}"),
        EventKind::ToolCall { id, name, input } => {
            format!("call {id} {name}: {}", body(input, false))
        }
        EventKind::ToolResult {
            id,
            output,
            is_error,
        } => {
            let failed = if *is_error { " failed" } else { "" };
            format!("result {id}{failed}: {}", body(output, true))
        }
        EventKind::Subagent {
            id,
            tool_call,
            name,
            transcript,
            described,
        } => {
            let source = if *described { " described" } else { "" };
            format!("subagent {id} by {tool_call:?} named {name:?} in {transcript:?}{source}")
        }
        EventKind::Usage(usage) => format!(
            "usage {:?} by {:?} at {:?}: in {} read {} written {} for 1h {} out {} reasoning {}",
            usage.response,
            usage.model,
            usage.service_tier,
            usage.input,
            usage.cache_read,
            usage.cache_write,
            usage.cache_write_1h,
            usage.output,
            usage.reasoning
        ),
        EventKind::Error { message } => format!("error: {message}"),
        EventKind::Other { record } => format!("other: {}", record["type"]),
        EventKind::Unreadable { line } => format!("unreadable: {line}"),
    };
    format!("{file}: {kind}")
}

fn body(body: &Body, text: bool) -> String {
    match body {
        Body::Inline {
            value: serde_json::Value::String(string),
        } if text => string.clone(),
        Body::Inline { value } => {
            let mut value = value.clone();
            value.sort_all_objects();
            value.to_string()
        }
        Body::Preview { head, range } => format!(
            "{} bytes at {}: {head}",
            range.end - range.start,
            range.start
        ),
        Body::File { file, head } => format!("in {}: {head}", file.display()),
    }
}
