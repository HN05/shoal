//! Rules a field edit keeps for every record.
use proptest::collection::{btree_map, vec};
use proptest::prelude::*;
use serde_json::{Map, Value};
use shoal_core::test_support::properties::config;

use super::super::{EACH, FieldEdit, edited_text};

const SIZE: FieldEdit = FieldEdit::rename("notes", "record", &["parts", EACH, "size"], "bytes");
const BYTES: FieldEdit = FieldEdit::rename("notes", "record", &["parts", EACH, "bytes"], "size");
const KINDS: FieldEdit = FieldEdit::value("notes", "record", &["kinds"], "old", "new");

/// A value that holds neither field a rename names.
fn plain() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        "[a-d]{0,2}".prop_map(Value::from),
    ];
    leaf.prop_recursive(2, 12, 3, |inner| {
        prop_oneof![
            vec(inner.clone(), 0..3).prop_map(Value::Array),
            btree_map("[a-d]{1,2}", inner, 0..3)
                .prop_map(|map| Value::Object(map.into_iter().collect())),
        ]
    })
}

/// An item of `parts`: an object that may hold `size`, or a value of
/// another kind.
fn part() -> impl Strategy<Value = Value> {
    let object = (
        btree_map("[a-d]{1,2}", plain(), 0..3),
        proptest::option::of(plain()),
    );
    prop_oneof![
        3 => object.prop_map(|(fields, size)| {
            let mut object: Map<String, Value> = fields.into_iter().collect();
            object.extend(size.map(|size| ("size".to_owned(), size)));
            Value::Object(object)
        }),
        1 => plain(),
    ]
}

/// A record whose `parts` may hold the field `SIZE` renames, among fields
/// it leaves alone.
fn record() -> impl Strategy<Value = Value> {
    let parts = prop_oneof![3 => vec(part(), 0..4).prop_map(Value::Array), 1 => plain()];
    (btree_map("[a-d]{1,2}", plain(), 0..3), parts).prop_map(|(fields, parts)| {
        let mut record: Map<String, Value> = fields.into_iter().collect();
        record.insert("parts".to_owned(), parts);
        Value::Object(record)
    })
}

/// A record whose `kinds` holds a value or an array of values, some of
/// them the one `KINDS` renames.
fn kinds_record() -> impl Strategy<Value = Value> {
    let kind = prop_oneof![Just(Value::from("old")), Just(Value::from("new")), plain()];
    let kinds = prop_oneof![kind.clone(), vec(kind, 0..4).prop_map(Value::Array)];
    (btree_map("[a-d]{1,2}", plain(), 0..3), kinds).prop_map(|(fields, kinds)| {
        let mut record: Map<String, Value> = fields.into_iter().collect();
        record.insert("kinds".to_owned(), kinds);
        Value::Object(record)
    })
}

/// `record` edited by `field`, as the store reads the edited text.
fn edit(record: &Value, field: &FieldEdit) -> Option<Value> {
    let text = edited_text(&record.to_string(), field).expect("the edit applies");
    text.map(|text| serde_json::from_str(&text).expect("an edit writes JSON"))
}

/// `value` with each string `from` in it, or in its array, made `to`.
fn renamed(value: &Value, from: &str, to: &str) -> Value {
    match value {
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| renamed(item, from, to)).collect())
        }
        Value::String(text) if text == from => Value::from(to),
        other => other.clone(),
    }
}

proptest! {
    #![proptest_config(config())]

    /// A rename moves each value it finds and changes nothing else, so the
    /// opposite rename gives the record back; a record it finds nothing in
    /// stays as it was.
    #[test]
    fn a_rename_keeps_every_other_field(record in record()) {
        match edit(&record, &SIZE) {
            Some(renamed) => prop_assert_eq!(edit(&renamed, &BYTES), Some(record)),
            None => prop_assert_eq!(edit(&record, &BYTES), None),
        }
    }

    /// A migration that runs again finds nothing left to rename.
    #[test]
    fn a_second_rename_changes_nothing(record in record()) {
        let once = edit(&record, &SIZE).unwrap_or(record);
        prop_assert_eq!(edit(&once, &SIZE), None);
    }

    /// A value rename changes only the values it names, and once.
    #[test]
    fn a_value_rename_changes_only_its_values(record in kinds_record()) {
        let expected = {
            let mut expected = record.clone();
            expected["kinds"] = renamed(&record["kinds"], "old", "new");
            expected
        };
        let once = edit(&record, &KINDS);
        prop_assert_eq!(once.is_some(), record != expected);
        prop_assert_eq!(edit(&expected, &KINDS), None);
        prop_assert_eq!(once.unwrap_or(record), expected);
    }
}
