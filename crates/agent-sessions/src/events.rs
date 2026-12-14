use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Body;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub file: PathBuf,
    pub offset: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(flatten)]
    pub kind: EventKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    UserMessage {
        text: String,
    },
    AssistantText {
        text: String,
    },
    /// The agent's thinking, empty where the tool keeps only an encrypted
    /// form.
    Thinking {
        text: String,
    },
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
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_call: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transcript: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        described: bool,
    },
    Usage(TokenUsage),
    Error {
        message: String,
    },
    Other {
        record: Value,
    },
    Unreadable {
        line: String,
    },
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// The response, where the tool names it. A later usage of the same
    /// response replaces the earlier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
    /// Every input token, those read from or written to the cache included.
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// The part of `cache_write` the cache keeps for an hour, 0 where the
    /// tool records no lifetime.
    pub cache_write_1h: u64,
    pub output: u64,
    pub reasoning: u64,
}

#[cfg(test)]
mod tests;
