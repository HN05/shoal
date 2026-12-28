//! What Codex's tool calls edit, as their hooks report it: its shell
//! commands and `apply_patch`, whose patch names no lines, are
//! snapshotted before and after.
use std::path::PathBuf;

use serde_json::Value;
use shoal_protocol::edits::ToolEdit;

const CHANGING: [&str; 6] = [
    "Bash",
    "apply_patch",
    "shell",
    "local_shell",
    "exec_command",
    "unified_exec",
];

/// The tool whose input is a patch that names the files it writes.
pub(super) const WRITING: &str = "apply_patch";

const FILE_HEADERS: [&str; 4] = [
    "*** Add File: ",
    "*** Update File: ",
    "*** Delete File: ",
    "*** Move to: ",
];

pub(super) fn writes(event: &Value) -> Option<Vec<PathBuf>> {
    if event["tool_name"] != WRITING {
        return None;
    }
    let patch = event["tool_input"]["command"].as_str()?;
    let named = (patch.lines())
        .filter_map(|line| (FILE_HEADERS.iter()).find_map(|header| line.strip_prefix(header)));
    let paths = named.map(|path| crate::agents::hooks::absolute(event, path.trim()));
    Some(paths.collect())
}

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
