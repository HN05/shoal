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
    Body, EventKind, Framing, Record, TokenUsage, Tool,
    json::{Content, Json, content},
};

/// Records that carry nothing the events tell, such as the settings of a
/// turn.
const QUIET_RECORDS: &[&str] = &[
    "compacted",
    "inter_agent_communication_metadata",
    "session_meta",
    "token_usage_record",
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
    /// What each rollout last said of the requests it makes, which its
    /// usage reports leave out.
    settings: HashMap<PathBuf, Settings>,
}

/// The settings of a rollout's model requests.
#[derive(Debug, Default)]
struct Settings {
    /// The model, which each turn's context names.
    model: Option<String>,
    /// The service tier, which the thread's settings name.
    service_tier: Option<String>,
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

    fn record(&mut self, file: &Path, record: &Json) -> Record {
        let timestamp = record.string("timestamp");
        let payload = record.get("payload");
        let events = match (record.string("type").unwrap_or_default().as_str(), payload) {
            ("response_item", Some(payload)) => response_item(&payload),
            ("event_msg", Some(payload)) => self.report(file, &payload),
            ("turn_context", Some(context)) => {
                self.turn_context(file, &context);
                Some(Vec::new())
            }
            (kind, _) if QUIET_RECORDS.contains(&kind) => Some(Vec::new()),
            _ => None,
        };
        let events = events.unwrap_or_else(|| {
            vec![EventKind::Other {
                record: record.value(),
            }]
        });
        Record { timestamp, events }
    }

    fn reset(&mut self, file: &Path) {
        self.totals.remove(file);
        self.settings.remove(file);
    }
}

impl Codex {
    fn settings(&mut self, file: &Path) -> &mut Settings {
        self.settings.entry(file.to_owned()).or_default()
    }

    /// Keeps the model a turn's context names for the turn's usage.
    fn turn_context(&mut self, file: &Path, context: &Json) {
        self.settings(file).model = context.string("model");
    }

    /// Keeps the service tier the thread's settings name for its usage.
    fn thread_settings(&mut self, file: &Path, report: &Json) {
        let settings = report.get("thread_settings");
        self.settings(file).service_tier =
            settings.and_then(|settings| settings.string("service_tier"));
    }

    /// The events of a report, none when it does not recognise it.
    fn report(&mut self, file: &Path, report: &Json) -> Option<Vec<EventKind>> {
        let events = match report.string("type").unwrap_or_default().as_str() {
            "user_message" => vec![EventKind::UserMessage {
                text: report.string("message").unwrap_or_default(),
            }],
            "item_completed" => completed(&report.get("item")?)?,
            // Rollouts of Codex's legacy history report a subagent this way.
            "sub_agent_activity" => started(report, None).into_iter().collect(),
            "token_count" => self.usage(file, report).into_iter().collect(),
            "thread_settings_applied" => {
                self.thread_settings(file, report);
                Vec::new()
            }
            kind if QUIET_REPORTS.contains(&kind) => Vec::new(),
            _ => return None,
        };
        Some(events)
    }

    /// The tokens the last response used, once the session's total moved.
    fn usage(&mut self, file: &Path, report: &Json) -> Option<EventKind> {
        let info = report.get("info").filter(Json::is_object)?;
        let total = info.get("total_token_usage")?.value();
        if self.totals.get(file) == Some(&total) {
            return None;
        }
        self.totals.insert(file.to_owned(), total);
        let last = info.get("last_token_usage")?;
        let settings = self.settings(file);
        Some(EventKind::Usage(TokenUsage {
            response: None,
            model: settings.model.clone(),
            service_tier: settings.service_tier.clone(),
            input: last.count("input_tokens"),
            cache_read: last.count("cached_input_tokens"),
            cache_write: last.count("cache_write_input_tokens"),
            cache_write_1h: 0,
            output: last.count("output_tokens"),
            reasoning: last.count("reasoning_output_tokens"),
        }))
    }
}

/// The events of what the model saw or said, none when it does not
/// recognise it.
fn response_item(item: &Json) -> Option<Vec<EventKind>> {
    let named = |name: &str| Some(name.to_owned());
    let events = match item.string("type").unwrap_or_default().as_str() {
        "message" => message(item),
        "reasoning" => reasoning(item),
        "function_call" => vec![tool_call(item, item.string("name"), function_input(item))],
        "custom_tool_call" => vec![tool_call(item, item.string("name"), field(item, "input"))],
        "local_shell_call" => vec![tool_call(item, named("local_shell"), field(item, "action"))],
        "tool_search_call" => vec![tool_call(
            item,
            named("tool_search"),
            field(item, "arguments"),
        )],
        "web_search_call" => vec![tool_call(item, named("web_search"), field(item, "action"))],
        "image_generation_call" => vec![tool_call(
            item,
            named("image_generation"),
            field(item, "revised_prompt"),
        )],
        "function_call_output" | "custom_tool_call_output" => tool_result(item),
        "tool_search_output" => vec![EventKind::ToolResult {
            id: item.string("call_id").unwrap_or_default(),
            output: item.get("tools").map_or(Body::NULL, |tools| {
                Body::small_or_preview(&tools, |tools| Value::String(tools.raw().to_owned()))
            }),
            is_error: false,
        }],
        kind if QUIET_ITEMS.contains(&kind) => Vec::new(),
        _ => return None,
    };
    Some(events)
}

/// The input at `key` of `item`.
fn field(item: &Json, key: &str) -> Option<Body> {
    item.get(key).map(|input| Body::input(&input))
}

/// The agent's text. Other roles' messages are context Codex adds for the
/// model, or copies of the user's message, which a report tells.
fn message(item: &Json) -> Vec<EventKind> {
    if !item.is("role", "assistant") {
        return Vec::new();
    }
    content(item.get("content").as_ref()).told(|text| EventKind::AssistantText { text })
}

/// The reasoning's summary and its text, where Codex keeps them, a blank
/// line apart.
fn reasoning(item: &Json) -> Vec<EventKind> {
    let [summary, text] = ["summary", "content"].map(|key| content(item.get(key).as_ref()));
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

/// A call's arguments, which Codex writes as JSON in a string: when they
/// are small, the JSON they hold.
fn function_input(item: &Json) -> Option<Body> {
    let arguments = item.get("arguments")?;
    Some(Body::small_or_preview(&arguments, |arguments| {
        let parsed = arguments
            .as_string()
            .and_then(|text| serde_json::from_str(&text).ok());
        parsed.unwrap_or_else(|| arguments.value())
    }))
}

/// The call `item` makes of the tool `name`, with `input`.
fn tool_call(item: &Json, name: Option<String>, input: Option<Body>) -> EventKind {
    EventKind::ToolCall {
        id: item
            .string("call_id")
            .or_else(|| item.string("id"))
            .unwrap_or_default(),
        name: name.unwrap_or_default(),
        input: input.unwrap_or(Body::NULL),
    }
}

/// A tool's output, text or a list of blocks. Codex keeps no mark of a
/// failed call beyond its text.
fn tool_result(item: &Json) -> Vec<EventKind> {
    Body::output(item.get("output").as_ref(), |output| {
        EventKind::ToolResult {
            id: item.string("call_id").unwrap_or_default(),
            output,
            is_error: false,
        }
    })
}

/// The events of an item Codex completed: the user's message and the
/// subagents it started; none when it does not recognise the item.
fn completed(item: &Json) -> Option<Vec<EventKind>> {
    let events = match item.string("type").unwrap_or_default().as_str() {
        "UserMessage" => {
            content(item.get("content").as_ref()).told(|text| EventKind::UserMessage { text })
        }
        "SubAgentActivity" => started(item, item.string("id")).into_iter().collect(),
        kind if REPEATED_ITEMS.contains(&kind) => Vec::new(),
        _ => return None,
    };
    Some(events)
}

/// The subagent `activity` started, by the tool call `tool_call`; none for
/// its other activity, such as its completion.
fn started(activity: &Json, tool_call: Option<String>) -> Option<EventKind> {
    activity.is("kind", "started").then(|| EventKind::Subagent {
        id: activity.string("agent_thread_id").unwrap_or_default(),
        tool_call,
        name: activity.string("agent_path"),
        file: None,
        described: false,
    })
}

#[cfg(test)]
mod tests;
