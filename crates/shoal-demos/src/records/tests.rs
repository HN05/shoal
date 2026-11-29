use super::StoredLaunch;

/// Launches as demos' rows keep them, which take every part of their shape.
pub(super) fn launches() -> Vec<StoredLaunch> {
    let launches = serde_json::json!([
        {
            "id": "launch-0", "preset": "simulator", "viewer_command": ["serve-sim", "{udid}"],
            "environment": {"SHOAL_SIM_UDID": "UDID-1"},
            "host": "zmx", "group": "shoal", "place": "app", "data": {"socket": "/run/zmx"},
            "owned": true, "instance": "16435:1795721037",
            "nested": {"host": "herdr", "group": "shoal", "place": "pane-1",
                "data": {"socket": "/run/herdr"}, "owned": true, "instance": "1",
                "nested": {"host": "rex"}},
        },
        {
            "id": "launch-1", "preset": "web", "open": ["/"], "scheme": "https",
            "host": "rex",
        },
        {"id": "launch-2", "preset": "server", "scheme": "http", "host": "tmux"},
        {"id": "launch-3", "host": "zellij"},
        {"id": "launch-4", "host": "terminal"},
        {"id": "launch-5", "host": "herdr"},
    ]);
    serde_json::from_value(launches).unwrap()
}
