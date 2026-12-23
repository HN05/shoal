use serde_json::json;

use super::*;

fn paths(texts: &[&str]) -> Vec<Path> {
    (texts.iter())
        .flat_map(|text| Path::parse_all(text).unwrap())
        .collect()
}

fn picked(texts: &[&str], entity: &str) -> Vec<String> {
    let picked = paths_of(&paths(texts), Selector::parse(entity).unwrap());
    picked.iter().map(ToString::to_string).collect()
}

#[test]
fn a_picked_entity_shows_what_the_paths_of_its_kind_name() {
    assert_eq!(picked(&["m"], "m2"), ["m2"]);
    assert_eq!(picked(&["s/progress", "m"], "s3"), ["s3/progress"]);
    assert_eq!(picked(&["s/progress", "m"], "m1"), ["m1"]);
    assert_eq!(
        picked(&["s:working/name", "s3/name", "s3/log"], "s3"),
        ["s3/name", "s3/log"]
    );
}

#[test]
fn each_choice_is_its_selector_with_its_status_line() {
    let row = |selector: &str, kind: &str, name: &str, line: serde_json::Value| -> ViewRow {
        let entity = json!({"kind": kind, "id": name, "name": name});
        serde_json::from_value(json!({"selector": selector, "entity": entity, "line": line}))
            .unwrap()
    };
    let rows = [
        row(
            "r1",
            "repository",
            "shoal",
            json!({"kind": "repository", "name": "shoal", "spaces": 2}),
        ),
        row(
            "r2",
            "repository",
            "web",
            json!({"kind": "unread", "error": "the forge is offline"}),
        ),
    ];
    let entries = entries(&rows);
    let ids: Vec<&str> = entries.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["r1", "r2"]);
    assert!(entries[0].1.starts_with("shoal (r1)"), "{}", entries[0].1);
    assert!(
        entries[1].1.contains("the forge is offline"),
        "{}",
        entries[1].1
    );
}
