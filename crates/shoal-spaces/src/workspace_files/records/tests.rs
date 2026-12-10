use serde_json::json;

use super::*;

/// Who attached files, which takes every part of its shape.
pub(super) fn attachers() -> Vec<StoredAttacher> {
    serde_json::from_value(json!([
        {"kind": "user"},
        {"kind": "agent", "agent": "claude", "execution": "run-1", "session": "s1"},
        {"kind": "agent", "agent": "codex", "execution": "run-2"},
    ]))
    .unwrap()
}

/// The session files handoffs' copies copy, which take every part of their
/// shape.
pub(super) fn session_copies() -> Vec<StoredSessionCopy> {
    serde_json::from_value(json!([
        {"agent": "claude", "session": "s1", "integration": "claude",
            "file": "/sessions/s1.jsonl", "transcript": true},
        {"agent": "codex", "session": "s2", "integration": "codex",
            "file": "/sessions/s2/agent.jsonl"},
        {"agent": "other", "session": "s3", "integration": "none", "file": "/sessions/s3"},
        {"agent": "opencode", "session": "s4", "integration": "acp",
            "file": "/sessions/s4.jsonl"},
    ]))
    .unwrap()
}
