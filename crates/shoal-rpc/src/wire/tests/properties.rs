use std::collections::BTreeMap;

use proptest::{collection::vec, option, prelude::*};
use serde_json::{Value, json};
use shoal_core::test_support::properties::config;

use super::*;

/// An entry with a 64-bit ID, an optional size, a timestamp, a map whose
/// values may be null and nested entries.
fn entry_definitions() -> Map<String, Value> {
    let mut definitions = json!({
        "UnixTime": { "type": "integer", "format": "int64" },
        "Entry": {
            "type": "object",
            "properties": {
                "id": { "type": "integer", "format": "int64" },
                "size": { "type": ["integer", "null"], "format": "uint64", "minimum": 0 },
                "at": { "$ref": "#/components/schemas/UnixTime" },
                "labels": {
                    "type": "object",
                    "additionalProperties": { "type": ["integer", "null"], "format": "int64" },
                },
                "children": { "type": "array", "items": { "$ref": "#/components/schemas/Entry" } },
            },
            "required": ["id", "size", "at", "labels", "children"],
        },
    })
    .as_object()
    .unwrap()
    .clone();
    publish_definitions(&mut definitions);
    definitions
}

fn entry_schema() -> Value {
    json!({ "$ref": "#/components/schemas/Entry" })
}

type Fields = (i64, Option<u64>, i64, BTreeMap<String, Option<i64>>);

fn entry_with(children: Vec<Value>) -> impl Strategy<Value = Value> {
    let labels = proptest::collection::btree_map("[a-c]", option::of(any::<i64>()), 0..3);
    (any::<i64>(), option::of(any::<u64>()), any::<i64>(), labels).prop_map(
        move |(id, size, at, labels): Fields| {
            json!({ "id": id, "size": size, "at": at, "labels": labels, "children": children })
        },
    )
}

fn entry() -> impl Strategy<Value = Value> {
    let leaf = entry_with(Vec::new());
    leaf.prop_recursive(2, 8, 3, |inner| vec(inner, 0..3).prop_flat_map(entry_with))
}

/// `entry` as it reads back: a null size is absent, which its type reads
/// the same.
fn without_null_sizes(mut entry: Value) -> Value {
    let object = entry.as_object_mut().unwrap();
    if object["size"].is_null() {
        object.remove("size");
    }
    for child in object["children"].as_array_mut().unwrap() {
        *child = without_null_sizes(child.take());
    }
    entry
}

/// Fail unless `public` is `entry` in the public representation.
fn assert_public(entry: &Value, public: &Value) {
    assert_eq!(public["id"], json!(entry["id"].to_string()), "{public}");
    match &entry["size"] {
        Value::Null => assert!(public.get("size").is_none(), "{public}"),
        size => assert_eq!(public["size"], json!(size.to_string()), "{public}"),
    }
    assert_eq!(public["at"], entry["at"], "{public}");
    for (name, label) in entry["labels"].as_object().unwrap() {
        let shown = match label {
            Value::Null => Value::Null,
            label => json!(label.to_string()),
        };
        assert_eq!(public["labels"][name], shown, "{public}");
    }
    let children = entry["children"].as_array().unwrap();
    for (child, shown) in children.iter().zip(public["children"].as_array().unwrap()) {
        assert_public(child, shown);
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn values_read_back_exactly_from_their_public_representation(entry in entry()) {
        let definitions = entry_definitions();
        let mut value = entry.clone();

        Definitions(&definitions).to_public(&mut value, &entry_schema());
        Definitions(&definitions).to_internal(&mut value, &entry_schema());

        prop_assert_eq!(value, without_null_sizes(entry));
    }

    #[test]
    fn wide_integers_turn_decimal_while_timestamps_and_null_map_values_stay(entry in entry()) {
        let definitions = entry_definitions();
        let mut public = entry.clone();

        Definitions(&definitions).to_public(&mut public, &entry_schema());

        assert_public(&entry, &public);
    }
}
