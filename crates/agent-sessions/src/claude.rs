//! Claude Code's session files: the transcript `<id>.jsonl`, and beside it
//! the directory `<id>` with each subagent's transcript and description
//! under `subagents`.
mod persisted;
mod subagents;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use crate::{
    Body, EventKind, Framing, Record, TokenUsage, Tool,
    json::{Json, content, is_untold},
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

    fn record(&mut self, file: &Path, record: &Json) -> Record {
        if subagents::is_description(file) {
            let events = self.subagents.described(file, record);
            return Record {
                timestamp: None,
                events,
            };
        }
        let timestamp = record.string("timestamp");
        let events = match record.string("type").unwrap_or_default().as_str() {
            "user" => self.user(file, record),
            "assistant" => self.assistant(file, record),
            "system" => system(record),
            kind if QUIET_RECORDS.contains(&kind) => Vec::new(),
            _ => vec![EventKind::Other {
                record: record.value(),
            }],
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
    fn user(&mut self, file: &Path, record: &Json) -> Vec<EventKind> {
        if ["isMeta", "isCompactSummary"]
            .iter()
            .any(|flag| record.flag(flag))
        {
            return Vec::new();
        }
        let Some(content) = record
            .get("message")
            .and_then(|message| message.get("content"))
        else {
            return Vec::new();
        };
        let blocks = content.items().unwrap_or_else(|| vec![content]);
        let mut events = user_message(&blocks);
        for block in &blocks {
            events.extend(self.user_block(file, record, block));
        }
        events
    }

    /// What a block of the user's message tells besides its text: a tool's
    /// result, with the subagent it started, or a block it does not
    /// recognise.
    fn user_block(&mut self, file: &Path, record: &Json, block: &Json) -> Vec<EventKind> {
        match block.string("type").as_deref() {
            Some("tool_result") => {
                let mut events = tool_result(file, block);
                events.extend(self.subagents.started(file, record, block));
                events
            }
            Some("text") => Vec::new(),
            _ if is_untold(block) => Vec::new(),
            _ if block.is_object() => vec![EventKind::Other {
                record: block.value(),
            }],
            _ => Vec::new(),
        }
    }

    /// The agent's text, thinking and tool calls, with the response's
    /// usage once it changes. Messages Claude Code made itself make none,
    /// unless they report an error.
    fn assistant(&mut self, file: &Path, record: &Json) -> Vec<EventKind> {
        let Some(message) = record.get("message") else {
            return Vec::new();
        };
        let blocks = message.get("content");
        if record.flag("isApiErrorMessage") {
            return content(blocks.as_ref()).told(|message| EventKind::Error { message });
        }
        if message.is("model", SYNTHETIC_MODEL) {
            return Vec::new();
        }
        let blocks = blocks.and_then(|blocks| blocks.items());
        let mut events: Vec<_> = blocks
            .unwrap_or_default()
            .iter()
            .map(assistant_block)
            .collect();
        events.extend(self.usage(file, &message));
        events
    }

    /// The usage of `message`'s response, when it differs from the last
    /// the transcript told.
    fn usage(&mut self, file: &Path, message: &Json) -> Option<EventKind> {
        let usage = token_usage(message)?;
        if self.usage.get(file) == Some(&usage) {
            return None;
        }
        self.usage.insert(file.to_owned(), usage.clone());
        Some(EventKind::Usage(usage))
    }
}

/// The text blocks of a user's message, as one message.
fn user_message(blocks: &[Json]) -> Vec<EventKind> {
    let texts: Vec<_> = blocks
        .iter()
        .filter_map(|block| match block.as_string() {
            Some(text) => Some(text),
            None if block.is("type", "text") => block.string("text"),
            None => None,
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
fn tool_result(file: &Path, block: &Json) -> Vec<EventKind> {
    let event = |output| EventKind::ToolResult {
        id: block.string("tool_use_id").unwrap_or_default(),
        output,
        is_error: block.flag("is_error"),
    };
    let content = block.get("content");
    match content
        .as_ref()
        .and_then(|content| persisted::output(file, content))
    {
        Some(output) => vec![event(output)],
        None => Body::output(content.as_ref(), event),
    }
}

fn assistant_block(block: &Json) -> EventKind {
    match block.string("type").as_deref() {
        Some("text") => EventKind::AssistantText {
            text: block.string("text").unwrap_or_default(),
        },
        Some("thinking") => EventKind::Thinking {
            text: block.string("thinking").unwrap_or_default(),
        },
        Some("redacted_thinking") => EventKind::Thinking {
            text: String::new(),
        },
        Some("tool_use" | "server_tool_use") => EventKind::ToolCall {
            id: block.string("id").unwrap_or_default(),
            name: block.string("name").unwrap_or_default(),
            input: block
                .get("input")
                .map_or(Body::NULL, |input| Body::input(&input)),
        },
        _ => EventKind::Other {
            record: block.value(),
        },
    }
}

/// The tokens `message`'s response used. Claude Code counts input read
/// from and written to the cache apart from the rest.
fn token_usage(message: &Json) -> Option<TokenUsage> {
    let usage = message.get("usage").filter(Json::is_object)?;
    let cache_read = usage.count("cache_read_input_tokens");
    let cache_write = usage.count("cache_creation_input_tokens");
    let cache_write_1h = usage
        .get("cache_creation")
        .map_or(0, |lifetimes| lifetimes.count("ephemeral_1h_input_tokens"));
    let reasoning = usage
        .get("output_tokens_details")
        .map_or(0, |details| details.count("thinking_tokens"));
    Some(TokenUsage {
        response: message.string("id"),
        model: message.string("model"),
        service_tier: usage.string("service_tier"),
        input: usage.count("input_tokens") + cache_read + cache_write,
        cache_read,
        cache_write,
        cache_write_1h,
        output: usage.count("output_tokens"),
        reasoning,
    })
}

/// The error a system record reports, if any.
fn system(record: &Json) -> Vec<EventKind> {
    let content = || record.string("content");
    let message = match record.string("subtype").unwrap_or_default().as_str() {
        "api_error" => record
            .get("error")
            .and_then(|error| first_message(&error.value()))
            .or_else(content)
            .unwrap_or_else(|| "API error".to_owned()),
        "model_refusal_no_fallback" => record
            .string("apiRefusalExplanation")
            .or_else(content)
            .unwrap_or_else(|| "The model refused the request".to_owned()),
        subtype if QUIET_SYSTEM_RECORDS.contains(&subtype) => return Vec::new(),
        _ if record.is("level", "error") => content().unwrap_or_else(|| "Error".to_owned()),
        _ => {
            return vec![EventKind::Other {
                record: record.value(),
            }];
        }
    };
    vec![EventKind::Error { message }]
}

/// The first `message` in `error`, which nests the API's error in its own.
fn first_message(error: &serde_json::Value) -> Option<String> {
    let fields = error.as_object()?;
    let message = fields.get("message").and_then(serde_json::Value::as_str);
    let message = message.map(str::to_owned);
    message.or_else(|| fields.values().find_map(first_message))
}

#[cfg(test)]
mod tests;
