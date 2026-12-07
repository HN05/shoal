use super::{StoredClose, StoredOrigin, StoredOwner};

/// Queued closes, whose places and owners take every part of their shape.
pub(super) fn closes() -> Vec<StoredClose> {
    let demo = |(at, origin)| StoredClose {
        id: format!("close-{at}"),
        owner: StoredOwner::Demo("launch-1".into()),
        origin,
    };
    let mut closes: Vec<StoredClose> = places().into_iter().enumerate().map(demo).collect();
    let owned = serde_json::json!({"host": "zmx", "place": "demo", "owned": true});
    closes.push(StoredClose {
        id: "close-space".into(),
        owner: StoredOwner::Space("work".into()),
        origin: serde_json::from_value(owned).unwrap(),
    });
    closes
}

/// Places as queued closes keep them, which take every part of their shape.
fn places() -> Vec<StoredOrigin> {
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
