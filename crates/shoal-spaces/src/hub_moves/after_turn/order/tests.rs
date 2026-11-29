use serde_json::json;

use super::*;

/// Moves waiting for their agents' turns, which take every part of their
/// shape.
pub(super) fn samples() -> Vec<StoredOrder> {
    serde_json::from_value(json!([
        {"spaces": ["work"], "destination": {"kind": "machine", "machine": "laptop",
            "resume": true}, "recursive": true, "keep": true, "checkpoint": 3,
            "consent": "any", "check_only": true},
        {"spaces": ["work", "chat"], "destination": {"kind": "ssh", "host": "far",
            "shoal": "/opt/shoal", "resume": false}, "recursive": false,
            "consent": {"answered": "End work and chat?"}},
        {"spaces": [], "destination": {"kind": "ssh", "host": "near", "resume": true},
            "recursive": false},
        {"spaces": ["work"], "destination": {"kind": "file", "path": "/backups/work.shoal"},
            "recursive": true},
        {"spaces": ["work"], "destination": {"kind": "directory", "path": "/backups"},
            "recursive": true},
        {"spaces": ["work"], "destination": {"kind": "client", "path": "/tmp/work.shoal"},
            "recursive": true},
        {"spaces": ["work"], "destination": {"kind": "held"}, "recursive": true},
    ]))
    .unwrap()
}
