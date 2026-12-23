use serde_json::json;

use super::*;

#[test]
fn the_sources_of_details_are_named_with_those_of_the_views_once() {
    let line = json!({"kind": "machine", "name": "mini", "online": true, "agents": 0});
    let overview = json!({
        "line": {"selector": "m2", "line": line},
        "partial": ["the hub is offline", "r1/pr lists only its newest"],
    });
    let view: EntityView = serde_json::from_value(json!({
        "selector": "m2",
        "entity": {"kind": "machine", "id": "two", "name": "mini"},
        "details": {"overview": overview},
    }))
    .unwrap();
    let listed = ["the hub is offline".to_owned()];
    let named = partial(&listed, std::slice::from_ref(&view));
    assert_eq!(named, ["the hub is offline", "r1/pr lists only its newest"]);
}
