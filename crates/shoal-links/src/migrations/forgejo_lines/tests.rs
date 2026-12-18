use rmpv::Value;
use serde_json::json;

use super::read_line_comments;

fn snapshot(comments: serde_json::Value) -> Value {
    packed(&json!({"comments": comments, "errors": {}}))
}

/// `value` as MessagePack, as the store keeps a record.
fn packed(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Object(fields) => Value::Map(
            (fields.iter())
                .map(|(name, field)| (Value::from(name.as_str()), packed(field)))
                .collect(),
        ),
        serde_json::Value::Array(items) => Value::Array(items.iter().map(packed).collect()),
        serde_json::Value::String(text) => Value::from(text.as_str()),
        serde_json::Value::Bool(flag) => Value::from(*flag),
        other => unreachable!("no test record holds {other}"),
    }
}

/// The text field at `path` of `record`.
fn text<'a>(record: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut value = record;
    for name in path {
        let fields = value.as_map()?;
        value = &fields.iter().find(|(key, _)| key.as_str() == Some(name))?.1;
    }
    value.as_str()
}

#[test]
fn a_forgejo_review_loses_its_reply_count_and_its_line_comments_read_as_seen() {
    let old = json!({"body": "Fix it", "state": "REQUEST_CHANGES", "comments_count": 2,
        "stale": false, "dismissed": false, "updated_at": "t1"});
    let mut record = snapshot(json!({
        "reviews:3": {"fingerprint": old.to_string(), "author": "ann"},
        "discussion:4": {"fingerprint": json!({"body": "hi"}).to_string()},
    }));
    read_line_comments(&mut record).unwrap();
    let expected = json!({"body": "Fix it", "dismissed": false, "stale": false,
        "state": "REQUEST_CHANGES"});
    let fingerprint = text(&record, &["comments", "reviews:3", "fingerprint"]);
    assert_eq!(fingerprint, Some(expected.to_string().as_str()), "{record}");
    let discussion = text(&record, &["comments", "discussion:4", "fingerprint"]);
    assert_eq!(discussion, Some(json!({"body": "hi"}).to_string().as_str()));
    let fields = record.as_map().unwrap();
    let unread = fields
        .iter()
        .find(|(name, _)| name.as_str() == Some("unread_sources"));
    assert_eq!(
        unread.map(|(_, sources)| sources),
        Some(&Value::Array(vec!["inline".into()]))
    );
}

#[test]
fn another_forge_s_snapshot_stays_as_it_was() {
    let review = json!({"body": "", "state": "APPROVED"}).to_string();
    let mut record = snapshot(json!({"reviews:3": {"fingerprint": review}}));
    let before = record.clone();
    read_line_comments(&mut record).unwrap();
    assert_eq!(record, before);
}
