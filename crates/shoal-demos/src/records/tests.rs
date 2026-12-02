use super::{Journaled, StoredLaunch};

/// What core journals of launches, which takes every part of its shape.
pub(super) fn journaled() -> Vec<Journaled> {
    let journaled = serde_json::json!([
        {"preset": "simulator", "environment": {"SHOAL_SIM_UDID": "UDID-1"}},
        {"preset": "web"},
        {"preset": "server"},
        {},
    ]);
    serde_json::from_value(journaled).unwrap()
}

/// Launches as demos' rows in the demos schema keep them, which take every
/// part of their shape.
pub(super) fn launches() -> Vec<StoredLaunch> {
    let launches = serde_json::json!([
        {
            "id": "launch-0", "viewer_command": ["serve-sim", "{udid}"], "started_at": 1,
            "host": "zmx", "group": "shoal", "place": "app", "data": {"socket": "/run/zmx"},
            "owned": true, "instance": "16435:1795721037",
            "nested": {"host": "herdr", "group": "shoal", "place": "pane-1",
                "data": {"socket": "/run/herdr"}, "owned": true, "instance": "1",
                "nested": {"host": "rex"}},
        },
        {"id": "launch-1", "open": ["/"], "scheme": "https", "started_at": 1, "host": "rex"},
        {"id": "launch-2", "scheme": "http", "started_at": 1, "host": "tmux"},
        {"id": "launch-3", "started_at": 1, "host": "zellij"},
        {"id": "launch-4", "started_at": 1, "host": "terminal"},
        {"id": "launch-5", "started_at": 1, "host": "herdr"},
    ]);
    serde_json::from_value(launches).unwrap()
}
