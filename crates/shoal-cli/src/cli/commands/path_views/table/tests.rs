use serde_json::json;

use super::*;

fn view(value: serde_json::Value) -> EntityView {
    serde_json::from_value(value).unwrap()
}

fn paths(texts: &[&str]) -> Vec<Path> {
    (texts.iter())
        .flat_map(|text| Path::parse_all(text).unwrap())
        .collect()
}

#[test]
fn rows_show_properties_in_path_order_with_a_dash_where_none_is_recorded() {
    let machine = |name: &str| json!({"kind": "machine", "id": name, "name": name});
    let views = [
        view(
            json!({"selector": "m1", "entity": machine("desk"), "fields": [
                {"property": "state", "value": {"type": "text", "value": "online"}},
                {"property": "memory/free", "value": {"type": "bytes", "value": 2147483648_u64}},
            ]}),
        ),
        view(
            json!({"selector": "m2", "entity": machine("laptop"), "fields": [
                {"property": "state", "value": {"type": "text", "value": "offline"}},
            ]}),
        ),
        view(json!({"selector": "m3", "entity": machine("old"), "error": "machine m3 is gone"})),
    ];
    let properties = properties(&paths(&["m1/memory/free", "m/state,memory"]));
    assert_eq!(
        lines(&views, &properties, Palette::stdout(true)),
        [
            "             memory/free  state",
            "desk (m1)    2.0 GiB      online",
            "laptop (m2)  -            offline",
            "old (m3)  machine m3 is gone",
        ]
    );
}

#[test]
fn a_repository_shows_its_name_before_its_selector_and_a_space_its_selector() {
    let repository = json!({"kind": "repository", "id": "r-one", "name": "shoal"});
    let space = json!({"kind": "space", "id": "three", "name": "three"});
    assert_eq!(
        label(&view(json!({"selector": "r1", "entity": repository}))),
        "shoal (r1)"
    );
    assert_eq!(
        label(&view(json!({"selector": "s3", "entity": space}))),
        "s3"
    );
}

#[test]
fn paths_that_reach_nothing_show_no_header() {
    let properties = properties(&paths(&["m/name"]));
    assert!(lines(&[], &properties, Palette::stdout(true)).is_empty());
}

#[test]
fn a_row_keeps_what_was_read_before_why_the_rest_was_not() {
    let views = [view(json!({
        "selector": "pr42",
        "entity": {"kind": "item", "url": "https://forge.example/team/shoal/pulls/42"},
        "fields": [{"property": "title", "value": {"type": "text", "value": "Fix login"}}],
        "error": "checks is unknown: HTTP 500",
    }))];
    let properties = properties(&paths(&["pr42/title,checks"]));
    assert_eq!(
        lines(&views, &properties, Palette::stdout(true)),
        [
            "      title      checks",
            "pr42  Fix login  -       checks is unknown: HTTP 500",
        ]
    );
}
