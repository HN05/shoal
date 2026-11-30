//! Codex's session file, the rollout `rollout-<time>-<id>.jsonl`. Each
//! record has a `type` and a `payload`: a `response_item` is what the model
//! saw or said, an `event_msg` what Codex reported along the way.
//! [Agent sessions](../../../docs/design/agent-sessions.md) names where Codex
//! defines them.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::{
    EventKind, Framing, Record, TokenUsage, Tool,
    json::{Content, content, count, owned, string},
};

/// Records that carry nothing the events tell, such as the settings of a
/// turn.
const QUIET_RECORDS: &[&str] = &[
    "compacted",
    "inter_agent_communication_metadata",
    "session_meta",
    "token_usage_record",
    "turn_context",
    "world_state",
];

/// Response items that carry nothing the events tell. A message between
/// agents, and a compaction, carry their payload encrypted.
const QUIET_ITEMS: &[&str] = &[
    "additional_tools",
    "agent_message",
    "compaction",
    "compaction_summary",
    "configuration_update",
    "context_compaction",
];

/// Reports that carry nothing the events tell, or that repeat a response
/// item, as an agent's message does.
const QUIET_REPORTS: &[&str] = &[
    "agent_message",
    "agent_reasoning",
    "agent_reasoning_raw_content",
    "context_compacted",
    "entered_review_mode",
    "exited_review_mode",
    "image_generation_end",
    "item_started",
    "mcp_tool_call_end",
    "patch_apply_end",
    "task_complete",
    "task_started",
    "thread_goal_updated",
    "thread_settings_applied",
    "turn_aborted",
    "turn_complete",
    "turn_started",
    "web_search_end",
];

/// Completed items that repeat a response item, such as a command the
/// model ran through a tool call.
const REPEATED_ITEMS: &[&str] = &[
    "AgentMessage",
    "CollabAgentToolCall",
    "CommandExecution",
    "ContextCompaction",
    "DynamicToolCall",
    "EnteredReviewMode",
    "ExitedReviewMode",
    "Extension",
    "FileChange",
    "ImageGeneration",
    "ImageView",
    "McpToolCall",
    "Reasoning",
    "WebSearch",
];

/// Codex's format.
#[derive(Debug, Default)]
pub struct Codex {
    /// The session's total usage each rollout told last. Codex reports
    /// usage again when only its rate limits changed.
    totals: HashMap<PathBuf, Value>,
}

impl Tool for Codex {
    fn framing(&self, file: &Path) -> Framing {
        if file
            .extension()
            .is_some_and(|extension| extension == "jsonl")
        {
            Framing::Lines
        } else {
            Framing::Ignored
        }
    }

    fn record(&mut self, file: &Path, record: Value) -> Record {
        let timestamp = owned(&record, "timestamp");
        let payload = record.get("payload").unwrap_or(&Value::Null);
        let events = match string(&record, "type").unwrap_or_default() {
            "response_item" => response_item(payload),
            "event_msg" => self.report(file, payload),
            kind if QUIET_RECORDS.contains(&kind) => Some(Vec::new()),
            _ => None,
        };
        let events = events.unwrap_or_else(|| vec![EventKind::Other { record }]);
        Record { timestamp, events }
    }

    fn reset(&mut self, file: &Path) {
        self.totals.remove(file);
    }
}

impl Codex {
    /// The events of a report, none when it does not recognise it.
    fn report(&mut self, file: &Path, report: &Value) -> Option<Vec<EventKind>> {
        let events = match string(report, "type").unwrap_or_default() {
            "user_message" => vec![EventKind::UserMessage {
                text: owned(report, "message").unwrap_or_default(),
            }],
            "item_completed" => completed(report.get("item").unwrap_or(&Value::Null))?,
            // Rollouts of Codex's legacy history report a subagent this way.
            "sub_agent_activity" => started(report, None).into_iter().collect(),
            "token_count" => self.usage(file, report).into_iter().collect(),
            kind if QUIET_REPORTS.contains(&kind) => Vec::new(),
            _ => return None,
        };
        Some(events)
    }

    /// The tokens the last response used, once the session's total moved.
    fn usage(&mut self, file: &Path, report: &Value) -> Option<EventKind> {
        let info = report.get("info").filter(|info| info.is_object())?;
        let total = info.get("total_token_usage")?;
        if self.totals.get(file) == Some(total) {
            return None;
        }
        self.totals.insert(file.to_owned(), total.clone());
        let last = info.get("last_token_usage")?;
        Some(EventKind::Usage(TokenUsage {
            response: None,
            input: count(last, "input_tokens"),
            cache_read: count(last, "cached_input_tokens"),
            cache_write: count(last, "cache_write_input_tokens"),
            output: count(last, "output_tokens"),
            reasoning: count(last, "reasoning_output_tokens"),
        }))
    }
}

/// The events of what the model saw or said, none when it does not
/// recognise it.
fn response_item(item: &Value) -> Option<Vec<EventKind>> {
    let events = match string(item, "type").unwrap_or_default() {
        "message" => message(item),
        "reasoning" => reasoning(item),
        "function_call" => vec![tool_call(item, owned(item, "name"), function_input(item))],
        "custom_tool_call" => vec![tool_call(
            item,
            owned(item, "name"),
            item.get("input").cloned(),
        )],
        "local_shell_call" => vec![tool_call(
            item,
            Some("local_shell".to_owned()),
            item.get("action").cloned(),
        )],
        "tool_search_call" => vec![tool_call(
            item,
            Some("tool_search".to_owned()),
            item.get("arguments").cloned(),
        )],
        "web_search_call" => vec![tool_call(
            item,
            Some("web_search".to_owned()),
            item.get("action").cloned(),
        )],
        "image_generation_call" => vec![tool_call(
            item,
            Some("image_generation".to_owned()),
            item.get("revised_prompt").cloned(),
        )],
        "function_call_output" | "custom_tool_call_output" => tool_result(item),
        "tool_search_output" => vec![EventKind::ToolResult {
            id: owned(item, "call_id").unwrap_or_default(),
            output: item.get("tools").map(Value::to_string).unwrap_or_default(),
            is_error: false,
        }],
        kind if QUIET_ITEMS.contains(&kind) => Vec::new(),
        _ => return None,
    };
    Some(events)
}

/// The agent's text. Other roles' messages are context Codex adds for the
/// model, or copies of the user's message, which a report tells.
fn message(item: &Value) -> Vec<EventKind> {
    if string(item, "role") != Some("assistant") {
        return Vec::new();
    }
    content(item.get("content")).told(|text| EventKind::AssistantText { text })
}

/// The reasoning's summary and its text, where Codex keeps them, a blank
/// line apart.
fn reasoning(item: &Value) -> Vec<EventKind> {
    let [summary, text] = ["summary", "content"].map(|key| content(item.get(key)));
    let joined = [&summary.text, &text.text]
        .into_iter()
        .filter(|text| !text.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n\n");
    let reasoning = Content {
        text: joined,
        unrecognised: [summary.unrecognised, text.unrecognised].concat(),
    };
    reasoning.told(|text| EventKind::Thinking { text })
}

/// A call's arguments, which Codex writes as JSON in a string.
fn function_input(item: &Value) -> Option<Value> {
    let arguments = item.get("arguments")?;
    let parsed = arguments
        .as_str()
        .and_then(|arguments| serde_json::from_str(arguments).ok());
    Some(parsed.unwrap_or_else(|| arguments.clone()))
}

/// The call `item` makes of the tool `name`.
fn tool_call(item: &Value, name: Option<String>, input: Option<Value>) -> EventKind {
    EventKind::ToolCall {
        id: owned(item, "call_id")
            .or_else(|| owned(item, "id"))
            .unwrap_or_default(),
        name: name.unwrap_or_default(),
        input: input.unwrap_or(Value::Null),
    }
}

/// A tool's output, text or a list of blocks. Codex keeps no mark of a
/// failed call beyond its text.
fn tool_result(item: &Value) -> Vec<EventKind> {
    content(item.get("output")).told(|output| EventKind::ToolResult {
        id: owned(item, "call_id").unwrap_or_default(),
        output,
        is_error: false,
    })
}

/// The events of an item Codex completed: the user's message and the
/// subagents it started; none when it does not recognise the item.
fn completed(item: &Value) -> Option<Vec<EventKind>> {
    let events = match string(item, "type").unwrap_or_default() {
        "UserMessage" => content(item.get("content")).told(|text| EventKind::UserMessage { text }),
        "SubAgentActivity" => started(item, owned(item, "id")).into_iter().collect(),
        kind if REPEATED_ITEMS.contains(&kind) => Vec::new(),
        _ => return None,
    };
    Some(events)
}

/// The subagent `activity` started, by the tool call `tool_call`; none for
/// its other activity, such as its completion.
fn started(activity: &Value, tool_call: Option<String>) -> Option<EventKind> {
    (string(activity, "kind") == Some("started")).then(|| EventKind::Subagent {
        id: owned(activity, "agent_thread_id").unwrap_or_default(),
        tool_call,
        name: owned(activity, "agent_path"),
        file: None,
    })
}

#[cfg(test)]
mod tests;
