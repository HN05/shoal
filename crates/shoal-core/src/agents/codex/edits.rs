//! What Codex's tool calls edit, as their hooks report it: its shell
//! commands and `apply_patch`, whose patch names no lines, are
//! snapshotted before and after.
use serde_json::Value;
use shoal_protocol::edits::ToolEdit;

/// The tools whose calls edit files, by the names Codex's hook events
/// give them.
const CHANGING: [&str; 6] = [
    "Bash",
    "apply_patch",
    "shell",
    "local_shell",
    "exec_command",
    "unified_exec",
];

/// What the hook `event` of a tool call reports it edits.
pub(super) fn edit(event: &Value) -> Option<ToolEdit> {
    if !CHANGING.contains(&event["tool_name"].as_str()?) {
        return None;
    }
    let call = event["tool_use_id"].as_str()?.to_owned();
    match event["hook_event_name"].as_str()? {
        "PreToolUse" => Some(ToolEdit::Starts { call }),
        "PostToolUse" => Some(ToolEdit::Ends { call }),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
