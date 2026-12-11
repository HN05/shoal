//! The events a session's records make, alike for every tool.
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Body;

/// An event of a session, in the order its file holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// The session file whose record made it, as the follow names it.
    pub file: PathBuf,
    /// Where that record starts in the file.
    pub offset: u64,
    /// When the tool wrote the record, as the record states it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(flatten)]
    pub kind: EventKind,
}

/// What happened in a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    /// A message the user, or whoever prompts the agent, sent it.
    UserMessage {
        text: String,
    },
    /// Text the agent wrote.
    AssistantText {
        text: String,
    },
    /// The agent's thinking, empty where the tool keeps only an encrypted
    /// form.
    Thinking {
        text: String,
    },
    /// A call of a tool, which a [`EventKind::ToolResult`] with the same
    /// `id` answers.
    ToolCall {
        id: String,
        name: String,
        input: Body,
    },
    ToolResult {
        id: String,
        output: Body,
        /// Whether the call failed, where the tool marks that apart from
        /// the output; Codex does not.
        is_error: bool,
    },
    /// A session of a subagent the agent started. An app keeps the event
    /// of a subagent its description states over the others, and else the
    /// later one: pages and catch-ups may bring them in any order.
    Subagent {
        /// The subagent's own ID, as its tool names it.
        id: String,
        /// The tool call that started it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_call: Option<String>,
        /// What it was started for, or where it sits among the agents.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The session file its records come from, when it is one of this
        /// session's files.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transcript: Option<PathBuf>,
        /// Its description states it, where a tool call's result only
        /// implies where its records are.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        described: bool,
    },
    Usage(TokenUsage),
    /// An error the tool met, such as a failed model request.
    Error {
        message: String,
    },
    /// A record it does not recognise, or a part of one, as it was written.
    Other {
        record: Value,
    },
    /// A line that holds no JSON, as a file cut mid-write leaves.
    Unreadable {
        line: String,
    },
}

/// The tokens one model response used.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// The response, where the tool names it. A later usage of the same
    /// response replaces the earlier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<String>,
    /// The model that made the response, as the tool names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The service tier that served it, as the tool records it, such as
    /// `standard` or `priority`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
    /// Every input token, those read from or written to the cache included.
    pub input: u64,
    pub cache_read: u64,
    /// Every token written to the cache, for either lifetime.
    pub cache_write: u64,
    /// The part of `cache_write` the cache keeps for an hour, 0 where the
    /// tool records no lifetime.
    pub cache_write_1h: u64,
    /// Every output token, reasoning included.
    pub output: u64,
    pub reasoning: u64,
}

#[cfg(test)]
mod tests;
