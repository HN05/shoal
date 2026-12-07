use serde_json::json;

use super::{Json, content};

#[test]
fn blocks_give_their_text_and_keep_what_they_do_not_recognise() {
    let blocks = r#"[
        {"type": "text", "text": "first"},
        {"type": "image", "source": {}},
        {"type": "new_block", "payload": 1},
        {"type": "output_text", "text": "second"}
    ]"#;

    let read = content(Json::parse(blocks, 0).as_ref());

    assert_eq!(read.text, "first\nsecond");
    assert_eq!(
        read.unrecognised,
        [json!({"type": "new_block", "payload": 1})]
    );
}

#[test]
fn a_string_is_all_text_and_another_shape_is_unrecognised() {
    let string = content(Json::parse(r#""all text""#, 0).as_ref());
    let number = content(Json::parse("7", 0).as_ref());
    let missing = content(None);

    assert_eq!(
        (string.text.as_str(), string.unrecognised.len()),
        ("all text", 0)
    );
    assert_eq!(
        (number.text.as_str(), number.unrecognised),
        ("", vec![json!(7)])
    );
    assert_eq!((missing.text.as_str(), missing.unrecognised.len()), ("", 0));
}

#[test]
fn a_field_knows_where_its_file_holds_it() {
    let line = r#"  {"a": {"b": "text"}, "n": [1, 2]}"#;
    let record = Json::parse(line, 100).unwrap();

    let b = record.get("a").and_then(|a| a.get("b")).unwrap();
    let items = record.get("n").and_then(|n| n.items()).unwrap();

    let start = 100 + line.find("\"text\"").unwrap() as u64;
    assert_eq!(b.range(), start..start + 6);
    assert_eq!(b.as_string().as_deref(), Some("text"));
    let second = 100 + line.find('2').unwrap() as u64;
    assert_eq!(items[1].range(), second..second + 1);
}

#[test]
fn a_field_of_another_type_reads_as_absent() {
    let record = Json::parse(r#"{"s": 1, "n": "x", "f": "true"}"#, 0).unwrap();

    assert_eq!(record.string("s"), None);
    assert_eq!(record.count("n"), 0);
    assert!(!record.flag("f"));
    assert!(record.get("s").and_then(|s| s.get("x")).is_none());
}
