use serde_json::json;

use super::*;

fn failed(shown: serde_json::Value) -> bool {
    let mut view = json!({
        "selector": "pr3",
        "entity": {"kind": "item", "url": "https://forge.example/team/repo/pulls/3"},
    });
    let object = view.as_object_mut().unwrap();
    object.extend(shown.as_object().unwrap().clone());
    let view: EntityView = serde_json::from_value(view).unwrap();
    view.failed()
}

#[test]
fn a_view_fails_where_any_part_it_shows_is_unread() {
    let unread = json!({"unread": {"error": "the forge is offline"}});
    assert!(failed(
        json!({"line": {"kind": "unread", "error": "the forge is offline"}})
    ));
    assert!(failed(json!({"details": unread})));
    assert!(failed(json!({"error": "the forge is offline"})));
    assert!(failed(
        json!({"sections": [{"section": "diff", "shown": unread}]})
    ));
    assert!(!failed(
        json!({"sections": [{"section": "diff", "shown": {"summary": null}}]})
    ));
}
