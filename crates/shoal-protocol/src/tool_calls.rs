use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::approvals::ApprovalRequest;

/// A tool call that an agent served over ACP asks to make, which its
/// space's `agent_tool_calls` permission decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ToolCall {
    /// The agent's ID of the call, which tells apart two calls that do the
    /// same thing.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// What the call does, as the agent names it, such as `execute`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<serde_json::Value>,
}

/// The most characters of a call's input that its action shows. The
/// session file keeps the whole input.
const SHOWN_INPUT: usize = 1000;

impl ToolCall {
    /// The action that approving it binds and that its decider is shown:
    /// its title, kind, input and ID.
    pub fn action(&self) -> String {
        let mut action = match &self.title {
            Some(title) => format!("run the tool call \"{title}\""),
            None => "run a tool call".to_owned(),
        };
        if let Some(kind) = &self.kind {
            action.push_str(&format!(" ({kind})"));
        }
        if let Some(input) = &self.input {
            action.push_str(&format!(" with {}", shown_input(input)));
        }
        action.push_str(&format!(", call {}", self.id));
        action
    }
}

fn shown_input(input: &serde_json::Value) -> String {
    let text = input.to_string();
    match text.char_indices().nth(SHOWN_INPUT) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// What a tool call's agent receives: the call's allow option, its reject
/// option, or later, once the approval request it made is decided.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallVerdict {
    Allow,
    Reject,
    Pending(Box<ApprovalRequest>),
}

#[cfg(test)]
mod tests;
