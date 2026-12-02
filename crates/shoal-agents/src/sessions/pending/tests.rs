use super::StoredOrigin;

/// Places as queued closes keep them, which take every part of their shape.
pub(super) fn places() -> Vec<StoredOrigin> {
    let places = serde_json::json!([
        {
            "host": "zmx", "group": "shoal", "place": "demo", "data": {"socket": "/run/zmx"},
            "owned": true, "instance": "16435:1795721037",
            "nested": {"host": "herdr", "group": "shoal", "place": "pane-1",
                "data": {"socket": "/run/herdr"}, "owned": true, "instance": "1",
                "nested": {"host": "rex"}},
        },
        {"host": "rex"},
        {"host": "tmux"},
        {"host": "zellij"},
        {"host": "terminal"},
        {"host": "herdr"},
        {"host": "tmux", "place": "demo", "owned": true},
    ]);
    serde_json::from_value(places).unwrap()
}
