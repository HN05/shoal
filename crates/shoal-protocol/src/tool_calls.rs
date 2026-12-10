use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::approvals::ApprovalRequest;

/// A tool call that an agent served over ACP asks to make, which its
/// space's `agent_tool_calls` permission decides. Its texts keep to bounds
/// that keep a request well inside a daemon frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ToolCall {
    /// The agent's ID of the call, unique within its session.
    pub id: String,
    /// The ACP session the agent asks in.
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// What the call does, as the agent names it, such as `execute`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The JSON text of the tool's input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
}

/// The most characters of a call's ID, session or title that it keeps.
/// A longer ID or session keeps a digest of its whole text besides.
const KEPT_NAME: usize = 200;
/// The most characters of a call's input that it keeps. The session file
/// keeps the whole input.
const KEPT_INPUT: usize = 1000;

impl ToolCall {
    /// The call `id` of `session`, cut to its bounds.
    pub fn new(
        id: &str,
        session: &str,
        title: Option<&str>,
        kind: Option<&str>,
        input: Option<&serde_json::Value>,
    ) -> Self {
        Self {
            id: identifying(id),
            session: identifying(session),
            title: title.map(|title| cut(title, KEPT_NAME)),
            kind: kind.map(|kind| cut(kind, KEPT_NAME)),
            input: input.map(|input| cut(&input.to_string(), KEPT_INPUT)),
        }
    }

    /// The action that approving it binds and that its decider is shown:
    /// its title, kind, input, ID and session.
    pub fn action(&self) -> String {
        let mut action = match &self.title {
            Some(title) => format!("run the tool call \"{title}\""),
            None => "run a tool call".to_owned(),
        };
        if let Some(kind) = &self.kind {
            action.push_str(&format!(" ({kind})"));
        }
        if let Some(input) = &self.input {
            action.push_str(&format!(" with {input}"));
        }
        action.push_str(&format!(", call {} of session {}", self.id, self.session));
        action
    }
}

/// `text` as an ID that tells it apart from every other: whole, or cut with
/// the digest of its whole text where it is longer than [`KEPT_NAME`].
fn identifying(text: &str) -> String {
    use sha2::Digest as _;
    match text.chars().nth(KEPT_NAME) {
        Some(_) => {
            let digest = hex::encode(sha2::Sha256::digest(text.as_bytes()));
            format!("{} sha256:{digest}", cut(text, KEPT_NAME))
        }
        None => text.to_owned(),
    }
}

/// `text` cut to `kept` characters, marked with an ellipsis where it is.
fn cut(text: &str, kept: usize) -> String {
    match text.char_indices().nth(kept) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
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
