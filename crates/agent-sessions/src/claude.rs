//! Claude Code's session files: the transcript `<id>.jsonl`, and beside it
//! the directory `<id>` with each subagent's transcript and description
//! under `subagents`.
mod subagents;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::{
    EventKind, Framing, Record, TokenUsage, Tool,
    json::{content, count, is_untold, owned, string},
};
use subagents::Subagents;

/// Records that carry nothing the events tell, such as the requests the
/// tool sent and its bookkeeping.
const QUIET_RECORDS: &[&str] = &[
    "agent-name",
    "ai-title",
    "api-request",
    "api-request-blob",
    "api-request-shape",
    "artifact-autoreact-ledger",
    "artifact-comment-monitor",
    "atis-latch",
    "attachment",
    "bridge-session",
    "cost-state",
    "custom-title",
    "file-history-delta",
    "file-history-snapshot",
    "frame-link",
    "last-prompt",
    "mode",
    "permission-mode",
    "progress",
    "queue-operation",
    "relocated",
    "session-owner",
    "summary",
    "tools-used",
    "worktree-state",
];

/// System records that carry nothing the events tell.
const QUIET_SYSTEM_RECORDS: &[&str] = &[
    "away_summary",
    "bridge_status",
    "compact_boundary",
    "informational",
    "local_command",
    "model_refusal_fallback",
    "scheduled_task_fire",
    "stop_hook_summary",
    "turn_duration",
];

/// The model Claude Code names on messages it made itself, such as an API
/// error or "No response requested.", which used no tokens.
const SYNTHETIC_MODEL: &str = "<synthetic>";

/// Claude Code's format.
#[derive(Debug, Default)]
pub struct ClaudeCode {
    /// The usage each transcript told last, which it tells again on each
    /// block of the same response.
    usage: HashMap<PathBuf, TokenUsage>,
    subagents: Subagents,
}

impl Tool for ClaudeCode {
    fn framing(&self, file: &Path) -> Framing {
        if subagents::is_description(file) {
            Framing::Document
        } else if file
            .extension()
            .is_some_and(|extension| extension == "jsonl")
        {
            Framing::Lines
        } else {
            Framing::Ignored
        }
    }

    fn record(&mut self, file: &Path, record: Value) -> Record {
        if subagents::is_description(file) {
            let events = self.subagents.described(file, &record);
            return Record {
                timestamp: None,
                events,
            };
        }
        let timestamp = owned(&record, "timestamp");
        let events = match string(&record, "type").unwrap_or_default() {
            "user" => self.user(file, &record),
            "assistant" => self.assistant(file, &record),
            "system" => system(record),
            kind if QUIET_RECORDS.contains(&kind) => Vec::new(),
            _ => vec![EventKind::Other { record }],
        };
        Record { timestamp, events }
    }

    fn reset(&mut self, file: &Path) {
        self.usage.remove(file);
        self.subagents.reset(file);
    }
}

impl ClaudeCode {
    /// A message of the user's, or the results of the agent's tool calls.
    /// Messages Claude Code adds for the model alone, such as a
    /// compaction's summary, make none.
    fn user(&mut self, file: &Path, record: &Value) -> Vec<EventKind> {
        if ["isMeta", "isCompactSummary"]
            .iter()
            .any(|flag| is_set(record, flag))
        {
            return Vec::new();
        }
        let Some(content) = record
            .get("message")
            .and_then(|message| message.get("content"))
        else {
            return Vec::new();
        };
        let blocks = match content {
            Value::Array(blocks) => blocks.as_slice(),
            content => std::slice::from_ref(content),
        };
        let mut events = user_message(blocks);
        for block in blocks {
            events.extend(self.user_block(file, record, block));
        }
        events
    }

    /// What a block of the user's message tells besides its text: a tool's
    /// result, with the subagent it started, or a block it does not
    /// recognise.
    fn user_block(&mut self, file: &Path, record: &Value, block: &Value) -> Vec<EventKind> {
        match string(block, "type") {
            Some("tool_result") => {
                let mut events = tool_result(block);
                events.extend(self.subagents.started(file, record, block));
                events
            }
            Some("text") => Vec::new(),
            _ if is_untold(block) => Vec::new(),
            _ if block.is_object() => vec![EventKind::Other {
                record: block.clone(),
            }],
            _ => Vec::new(),
        }
    }

    /// The agent's text, thinking and tool calls, with the response's
    /// usage once it changes. Messages Claude Code made itself make none,
    /// unless they report an error.
    fn assistant(&mut self, file: &Path, record: &Value) -> Vec<EventKind> {
        let Some(message) = record.get("message") else {
            return Vec::new();
        };
        let blocks = message.get("content");
        if is_set(record, "isApiErrorMessage") {
            return content(blocks).told(|message| EventKind::Error { message });
        }
        if string(message, "model") == Some(SYNTHETIC_MODEL) {
            return Vec::new();
        }
        let blocks = blocks.and_then(Value::as_array).map(Vec::as_slice);
        let mut events: Vec<_> = blocks
            .unwrap_or_default()
            .iter()
            .map(assistant_block)
            .collect();
        events.extend(self.usage(file, message));
        events
    }

    /// The usage of `message`'s response, when it differs from the last
    /// the transcript told.
    fn usage(&mut self, file: &Path, message: &Value) -> Option<EventKind> {
        let usage = token_usage(message)?;
        if self.usage.get(file) == Some(&usage) {
            return None;
        }
        self.usage.insert(file.to_owned(), usage.clone());
        Some(EventKind::Usage(usage))
    }
}

/// Whether `record` has the flag `key` set.
fn is_set(record: &Value, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool) == Some(true)
}

/// The text blocks of a user's message, as one message.
fn user_message(blocks: &[Value]) -> Vec<EventKind> {
    let texts: Vec<_> = blocks
        .iter()
        .filter_map(|block| match block {
            Value::String(text) => Some(text.as_str()),
            block if string(block, "type") == Some("text") => string(block, "text"),
            _ => None,
        })
        .collect();
    if texts.is_empty() {
        return Vec::new();
    }
    vec![EventKind::UserMessage {
        text: texts.join("\n"),
    }]
}

/// A tool's result, then the blocks of its output it does not recognise.
fn tool_result(block: &Value) -> Vec<EventKind> {
    content(block.get("content")).told(|output| EventKind::ToolResult {
        id: owned(block, "tool_use_id").unwrap_or_default(),
        output,
        is_error: is_set(block, "is_error"),
    })
}

fn assistant_block(block: &Value) -> EventKind {
    match string(block, "type") {
        Some("text") => EventKind::AssistantText {
            text: owned(block, "text").unwrap_or_default(),
        },
        Some("thinking") => EventKind::Thinking {
            text: owned(block, "thinking").unwrap_or_default(),
        },
        Some("redacted_thinking") => EventKind::Thinking {
            text: String::new(),
        },
        Some("tool_use" | "server_tool_use") => EventKind::ToolCall {
            id: owned(block, "id").unwrap_or_default(),
            name: owned(block, "name").unwrap_or_default(),
            input: block.get("input").cloned().unwrap_or(Value::Null),
        },
        _ => EventKind::Other {
            record: block.clone(),
        },
    }
}

/// The tokens `message`'s response used. Claude Code counts input read
/// from and written to the cache apart from the rest.
fn token_usage(message: &Value) -> Option<TokenUsage> {
    let usage = message.get("usage").filter(|usage| usage.is_object())?;
    let cache_read = count(usage, "cache_read_input_tokens");
    let cache_write = count(usage, "cache_creation_input_tokens");
    let reasoning = usage
        .get("output_tokens_details")
        .map_or(0, |details| count(details, "thinking_tokens"));
    Some(TokenUsage {
        response: owned(message, "id"),
        input: count(usage, "input_tokens") + cache_read + cache_write,
        cache_read,
        cache_write,
        output: count(usage, "output_tokens"),
        reasoning,
    })
}

/// The error a system record reports, if any.
fn system(record: Value) -> Vec<EventKind> {
    let message = match string(&record, "subtype").unwrap_or_default() {
        "api_error" => record
            .get("error")
            .and_then(first_message)
            .or_else(|| string(&record, "content"))
            .unwrap_or("API error"),
        "model_refusal_no_fallback" => string(&record, "apiRefusalExplanation")
            .or_else(|| string(&record, "content"))
            .unwrap_or("The model refused the request"),
        subtype if QUIET_SYSTEM_RECORDS.contains(&subtype) => return Vec::new(),
        _ if string(&record, "level") == Some("error") => {
            string(&record, "content").unwrap_or("Error")
        }
        _ => return vec![EventKind::Other { record }],
    };
    vec![EventKind::Error {
        message: message.to_owned(),
    }]
}

/// The first `message` in `error`, which nests the API's error in its own.
fn first_message(error: &Value) -> Option<&str> {
    match error {
        Value::Object(fields) => {
            string(error, "message").or_else(|| fields.values().find_map(first_message))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
