use serde_json::json;

use super::*;

fn paths(texts: &[&str]) -> Vec<Path> {
    (texts.iter())
        .flat_map(|text| Path::parse_all(text).unwrap())
        .collect()
}

fn shape(texts: &[&str]) -> Result<Shape> {
    Shape::of(&paths(texts))
}

#[test]
fn properties_join_in_rows_and_sets_join_in_status_lines() {
    assert_eq!(shape(&["m/name", "m1/memory/free"]).unwrap(), Shape::Fields);
    assert_eq!(shape(&["s:blocked/pr"]).unwrap(), Shape::Lines);
    assert_eq!(shape(&["s3", "s:blocked"]).unwrap(), Shape::Lines);
    assert_eq!(shape(&["s3"]).unwrap(), Shape::Entity);
    assert_eq!(shape(&["s3/progress"]).unwrap(), Shape::Section);
}

#[test]
fn paths_of_different_shapes_are_refused_apart() {
    let message = shape(&["m/name", "s3"]).unwrap_err().to_string();
    assert!(message.contains("m/name, s3 mix them"), "{message}");
    for texts in [&["s12/progress,diff"][..], &["s3/progress", "s4/progress"]] {
        let message = shape(texts).unwrap_err().to_string();
        assert!(message.contains("one section at a time"), "{message}");
    }
    let message = shape(&["s:blocked/progress"]).unwrap_err().to_string();
    assert!(message.contains("as in s1/progress"), "{message}");
}

#[test]
fn rows_show_properties_in_path_order_with_a_dash_where_none_is_recorded() {
    let rows: FieldRows = serde_json::from_value(json!({
        "rows": [
            {"selector": "m1", "fields": [
                {"property": "name", "value": {"type": "text", "value": "desk"}},
                {"property": "memory/free", "value": {"type": "bytes", "value": 2147483648_u64}},
            ]},
            {"selector": "m2", "fields": [{"property": "name", "value": {"type": "text", "value": "laptop"}}]},
            {"selector": "m3", "fields": [], "error": "machine m3 is gone"},
        ],
        "total": 4,
        "next": "m3",
    }))
    .unwrap();
    let properties = named_properties(&paths(&["m1/memory/free", "m/name,memory"]));
    let lines = field_lines(&rows, &properties, Palette::stdout(true));
    assert_eq!(
        lines,
        [
            "    memory/free  name",
            "m1  2.0 GiB      desk",
            "m2  -            laptop",
            "m3  machine m3 is gone",
            "3 of 4 shown; more with --after m3",
        ]
    );
}
