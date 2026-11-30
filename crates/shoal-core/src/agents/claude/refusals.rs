//! Claude Code's events for refused calls: `PermissionDenied` follows a
//! call its auto mode refuses, and `PostToolBatch` the batch the call was
//! in, before the next model request, where a hook may add context.
use serde_json::{Value, json};

use crate::agents::refused_calls::{RECORDS, RefusalEvent};

/// The tool whose refused calls may run a `shoal` command, as a hook
/// matcher.
const SHELL: &str = "Bash";

/// The groups that record a refused shell call and give the agent the
/// note it needs after the batch it was in. `PostToolBatch` takes no
/// matcher, so its group runs Shoal only once a refusal is recorded. Neither
/// ever fails or blocks the agent.
pub(super) fn hooks(shoal: &str) -> [(&'static str, Value); 2] {
    let command = format!(
        "{shoal} internal refused-call --integration {} 2>/dev/null || true",
        crate::ai::IntegrationKind::Claude.as_str()
    );
    let group = |command: String| json!({"hooks": [{"type": "command", "command": command, "timeout": 10}]});
    let mut refused = group(command.clone());
    refused["matcher"] = SHELL.into();
    let recorded = format!("[ -d \"${{TMPDIR:-/tmp}}/{RECORDS}\" ] || exit 0; {command}");
    [
        ("PermissionDenied", refused),
        ("PostToolBatch", group(recorded)),
    ]
}

/// What a `PermissionDenied` event for a shell call, or a `PostToolBatch`
/// event, says.
pub(super) fn event(event: &Value) -> Option<RefusalEvent> {
    match event["hook_event_name"].as_str()? {
        "PermissionDenied" if event["tool_name"] == SHELL => Some(RefusalEvent::Refused {
            call: event["tool_use_id"].as_str()?.to_owned(),
            command: event["tool_input"]["command"].as_str()?.to_owned(),
        }),
        "PostToolBatch" => Some(RefusalEvent::Batch {
            calls: (event["tool_calls"].as_array()?.iter())
                .filter_map(|call| call["tool_use_id"].as_str().map(str::to_owned))
                .collect(),
        }),
        _ => None,
    }
}
