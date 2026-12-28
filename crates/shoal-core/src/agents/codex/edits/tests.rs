use serde_json::json;
use shoal_protocol::edits::ToolEdit;

use super::{edit, writes};

#[test]
fn a_patch_and_a_command_are_snapshotted_and_other_tools_change_nothing() {
    let event = |event: &str, tool: &str| {
        edit(&json!({"hook_event_name": event, "tool_name": tool, "tool_use_id": "call_1"}))
    };
    let call = "call_1".to_owned();
    assert_eq!(
        event("PreToolUse", "apply_patch"),
        Some(ToolEdit::Starts { call: call.clone() })
    );
    assert_eq!(event("PostToolUse", "Bash"), Some(ToolEdit::Ends { call }));
    assert_eq!(event("PostToolUse", "update_plan"), None);
}

#[test]
fn a_patch_names_every_file_it_writes_and_a_command_names_none() {
    let patch = "*** Begin Patch\n*** Update File: src/a.rs\n*** Move to: src/b.rs\n@@\n-a\n+b\n\
                 *** Add File: /tmp/note\n+text\n*** Delete File: old.rs\n*** End Patch\n";
    let writes = |tool: &str| {
        writes(&json!({"cwd": "/work", "tool_name": tool, "tool_input": {"command": patch}}))
    };
    let named = [
        "/work/src/a.rs",
        "/work/src/b.rs",
        "/tmp/note",
        "/work/old.rs",
    ];
    assert_eq!(writes("apply_patch"), Some(named.map(Into::into).to_vec()));
    assert_eq!(writes("Bash"), None);
}
