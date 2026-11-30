use serde_json::json;

use super::content;

#[test]
fn blocks_give_their_text_and_keep_what_they_do_not_recognise() {
    let blocks = json!([
        {"type": "text", "text": "first"},
        {"type": "image", "source": {}},
        {"type": "new_block", "payload": 1},
        {"type": "output_text", "text": "second"},
    ]);

    let read = content(Some(&blocks));

    assert_eq!(read.text, "first\nsecond");
    assert_eq!(
        read.unrecognised,
        [json!({"type": "new_block", "payload": 1})]
    );
}

#[test]
fn a_string_is_all_text_and_another_shape_is_unrecognised() {
    let string = content(Some(&json!("all text")));
    let number = content(Some(&json!(7)));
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
