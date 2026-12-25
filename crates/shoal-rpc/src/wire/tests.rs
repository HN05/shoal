use serde_json::json;

use super::*;

fn published(mut schema: Value) -> Value {
    publish_schema(&mut schema);
    schema
}

#[test]
fn publishes_wide_integers_as_decimal_strings() {
    let schema = published(json!({
        "type": "object",
        "properties": {
            "id": { "type": "integer", "format": "int64" },
            "size": { "type": ["integer", "null"], "format": "uint64", "minimum": 0 },
            "count": { "type": "integer", "format": "uint", "minimum": 0 },
            "number": { "type": "integer", "format": "uint32", "minimum": 0 },
        },
        "required": ["id", "size", "count", "number"],
    }));

    assert_eq!(
        schema["properties"],
        json!({
            "id": { "type": "string", "format": "int64", "pattern": DECIMAL_PATTERN },
            "size": { "type": "string", "format": "uint64", "pattern": DECIMAL_PATTERN },
            "count": { "type": "integer", "format": "uint", "minimum": 0 },
            "number": { "type": "integer", "format": "uint32", "minimum": 0 },
        })
    );
}

#[test]
fn publishes_nullable_properties_as_optional() {
    let schema = published(json!({
        "type": "object",
        "properties": {
            "name": { "type": ["string", "null"] },
            "agent": { "anyOf": [{ "$ref": "#/components/schemas/Agent" }, { "type": "null" }] },
            "state": { "type": ["string", "null"], "enum": ["open", null] },
            "kind": { "type": "string" },
        },
        "required": ["name", "agent", "state", "kind"],
    }));

    assert_eq!(schema["required"], json!(["kind"]));
    assert_eq!(
        schema["properties"]["agent"],
        json!({ "allOf": [{ "$ref": "#/components/schemas/Agent" }] })
    );
    assert_eq!(
        schema["properties"]["state"],
        json!({ "type": "string", "enum": ["open"] })
    );
}

#[test]
fn leaves_integers_in_data_keywords() {
    let schema = published(json!({
        "type": "integer",
        "format": "uint32",
        "default": { "type": "integer", "format": "int64" },
    }));

    assert_eq!(
        schema["default"],
        json!({ "type": "integer", "format": "int64" })
    );
}

fn definitions() -> Map<String, Value> {
    let mut definitions = json!({
        "UnixTime": { "type": "integer", "format": "int64" },
        "Post": {
            "type": "object",
            "properties": {
                "id": { "type": "integer", "format": "int64" },
                "created_at": { "$ref": "#/components/schemas/UnixTime" },
                "values": { "type": "object", "additionalProperties": true },
            },
            "required": ["id", "created_at"],
        },
        "Record": {
            "oneOf": [
                {
                    "type": "object",
                    "properties": {
                        "kind": { "const": "post" },
                        "record": { "$ref": "#/components/schemas/Post" },
                    },
                    "required": ["kind", "record"],
                },
                {
                    "type": "object",
                    "properties": {
                        "kind": { "const": "count" },
                        "record": { "type": "integer", "format": "uint32" },
                    },
                    "required": ["kind", "record"],
                },
            ],
        },
    })
    .as_object()
    .unwrap()
    .clone();
    publish_definitions(&mut definitions);
    definitions
}

#[test]
fn converts_wide_integers_and_keeps_timestamps_numbers() {
    let definitions = definitions();
    let schema = json!({ "type": "array", "items": { "$ref": "#/components/schemas/Post" } });
    let mut value =
        json!([{ "id": 9_007_199_254_740_993_i64, "created_at": 1_700_000_000, "values": {} }]);

    Definitions(&definitions).to_public(&mut value, &schema);

    assert_eq!(
        value,
        json!([{ "id": "9007199254740993", "created_at": 1_700_000_000, "values": {} }])
    );
}

#[test]
fn takes_the_branch_its_tag_names() {
    let definitions = definitions();
    let schema = json!({ "$ref": "#/components/schemas/Record" });
    let mut post = json!({ "kind": "post", "record": { "id": 4, "created_at": 1 } });
    let mut count = json!({ "kind": "count", "record": 4 });

    Definitions(&definitions).to_public(&mut post, &schema);
    Definitions(&definitions).to_public(&mut count, &schema);

    assert_eq!(post["record"]["id"], json!("4"));
    assert_eq!(count["record"], json!(4));
}

#[test]
fn omits_null_fields_but_keeps_null_map_values() {
    let mut definitions = definitions();
    let post = definitions.get_mut("Post").unwrap();
    post["properties"]["note"] = json!({ "type": "string" });
    let schema = json!({ "$ref": "#/components/schemas/Post" });
    let mut value = json!({ "id": 1, "created_at": 1, "note": null, "values": { "kept": null } });

    Definitions(&definitions).to_public(&mut value, &schema);

    assert_eq!(
        value,
        json!({ "id": "1", "created_at": 1, "values": { "kept": null } })
    );
}

#[test]
fn keeps_a_required_field_that_holds_null() {
    let mut definitions = definitions();
    let post = definitions.get_mut("Post").unwrap();
    post["properties"]["value"] = json!(true);
    post["required"] = json!(["id", "created_at", "value"]);
    let schema = json!({ "$ref": "#/components/schemas/Post" });
    let mut value = json!({ "id": 1, "created_at": 1, "value": null });

    Definitions(&definitions).to_public(&mut value, &schema);

    assert_eq!(value, json!({ "id": "1", "created_at": 1, "value": null }));
}

#[test]
fn reads_decimal_strings_back_exactly() {
    let definitions = definitions();
    let schema = json!({ "$ref": "#/components/schemas/Post" });
    let cases = [
        (json!("-9223372036854775808"), json!(i64::MIN)),
        (json!("18446744073709551615"), json!(u64::MAX)),
        (json!("9007199254740993"), json!(9_007_199_254_740_993_i64)),
        (json!("1.5"), json!("1.5")),
        (json!("18446744073709551616"), json!("18446744073709551616")),
    ];
    for (public, read) in cases {
        let mut value = json!({ "id": public, "created_at": 1 });

        Definitions(&definitions).to_internal(&mut value, &schema);

        assert_eq!(value["id"], read, "{public}");
    }
}

#[test]
fn round_trips_the_limits_of_64_bit_integers() {
    let definitions = definitions();
    let schema = json!({ "$ref": "#/components/schemas/Post" });
    for id in [
        json!(i64::MIN),
        json!(i64::MAX),
        json!(u64::MAX),
        json!(1_i64 << 53),
    ] {
        let mut value = json!({ "id": id, "created_at": 1 });

        Definitions(&definitions).to_public(&mut value, &schema);
        let public = value["id"].clone();
        Definitions(&definitions).to_internal(&mut value, &schema);

        assert!(public.is_string(), "{public}");
        assert_eq!(value["id"], id);
    }
}

mod properties;
