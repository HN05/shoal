use serde_json::{Value, json};

use super::*;
use crate::test_support::{document, post_params};

fn model(params: Value, schemas: Value) -> Result<Model, Error> {
    Model::build(&Document::parse(&document(params, schemas))?)
}

fn body<'a>(model: &'a Model, name: &str) -> &'a Body {
    &model.definitions[name].body
}

#[test]
fn an_unsupported_keyword_names_the_field() {
    let params = json!([
        {"name": "thread", "schema": {"type": "string"}, "required": true},
        {"name": "text", "schema": {"type": "string", "not": {"enum": ["x"]}}},
    ]);

    let error = model(params, json!({})).unwrap_err();

    assert_eq!(
        error,
        Error::new(
            "method shoal/threads/post, param text",
            "its schema uses `not`, which this generator does not read"
        )
    );
}

#[test]
fn the_required_target_goes_apart_from_the_other_params() {
    let model = model(post_params(), json!({})).unwrap();

    let post = &model.methods[0];

    assert_eq!(
        (post.subject.as_deref(), post.operation.as_str()),
        (Some("threads"), "post")
    );
    assert_eq!(
        post.target.as_ref().map(|target| target.name.as_str()),
        Some("thread")
    );
    let params: Vec<&str> = post
        .params
        .iter()
        .map(|param| param.name.as_str())
        .collect();
    assert_eq!(params, ["text"]);
}

#[test]
fn a_tagged_union_names_its_members_and_their_tags_by_tag() {
    let model = model(post_params(), json!({})).unwrap();

    let Body::Union(union) = body(&model, "Update") else {
        panic!("{:?}", body(&model, "Update"));
    };

    assert_eq!(
        union.members,
        [
            Type::Named("UpdateChanged".into()),
            Type::Named("UpdateEnded".into())
        ]
    );
    assert_eq!(
        union.tag,
        Some(Tag {
            field: "kind".into(),
            values: "UpdateKind".into()
        })
    );
    assert_eq!(
        *body(&model, "UpdateKind"),
        Body::Enum(vec!["changed".into(), "ended".into()])
    );
}

#[test]
fn alternatives_without_a_tag_take_the_name_of_the_field_they_require() {
    let schemas = json!({
        "SentFile": {
            "type": "object",
            "properties": {"name": {"type": "string"}},
            "required": ["name"],
            "anyOf": [
                {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]},
                {"type": "object", "properties": {"machine": {"type": "string"}}, "required": ["machine"]},
            ],
        },
    });

    let model = model(post_params(), schemas).unwrap();

    let Body::Union(union) = body(&model, "SentFile") else {
        panic!("{:?}", body(&model, "SentFile"));
    };
    assert_eq!(
        union.members,
        [
            Type::Named("SentFilePath".into()),
            Type::Named("SentFileMachine".into())
        ]
    );
    let Body::Record(fields) = body(&model, "SentFileMachine") else {
        panic!("{:?}", body(&model, "SentFileMachine"));
    };
    let names: Vec<&str> = fields.iter().map(|field| field.name.as_str()).collect();
    assert_eq!(names, ["name", "machine"]);
}

#[test]
fn wide_integers_pairs_and_inline_enums_keep_their_shape() {
    let schemas = json!({
        "Post": {
            "type": "object",
            "properties": {
                "id": {"type": "string", "format": "int64", "pattern": "^-?[0-9]+$"},
                "lines": {"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2},
                "side": {"type": "string", "enum": ["opener", "holder"]},
                "number": {"description": "Its number.", "allOf": [{"$ref": "#/components/schemas/Number"}]},
            },
            "required": ["id"],
        },
        "Number": {"type": "integer", "format": "uint32"},
    });

    let model = model(post_params(), schemas).unwrap();

    let Body::Record(fields) = body(&model, "Post") else {
        panic!("{:?}", body(&model, "Post"));
    };
    let types: BTreeMap<&str, &Type> = (fields.iter())
        .map(|field| (field.name.as_str(), &field.ty))
        .collect();
    assert_eq!(
        types,
        BTreeMap::from([
            ("id", &Type::WideInteger),
            ("lines", &Type::Tuple(vec![Type::Integer, Type::Integer])),
            ("number", &Type::Named("Number".into())),
            ("side", &Type::Named("PostSide".into())),
        ])
    );
    assert_eq!(*body(&model, "Number"), Body::Alias(Type::Integer));
}

#[test]
fn events_combine_each_update_with_the_kinds_of_record_it_carries() {
    let model = model(post_params(), json!({})).unwrap();

    assert_eq!(model.events, ["ended", "space.changed", "thread.changed"]);
}

#[test]
fn errors_are_the_values_of_the_failures_code() {
    let model = model(post_params(), json!({})).unwrap();

    assert_eq!(model.errors, ["not_found", "protocol_mismatch"]);
}

#[test]
fn a_fixed_length_array_longer_than_a_tuple_is_refused() {
    let params = json!([
        {"name": "thread", "schema": {"type": "string"}, "required": true},
        {"name": "lines", "schema": {"type": "array", "items": {"type": "integer"}, "minItems": 20, "maxItems": 20}},
    ]);

    let error = model(params, json!({})).unwrap_err();

    assert_eq!(
        error,
        Error::new(
            "method shoal/threads/post, param lines",
            "an array of 20 items, more than a tuple of 16"
        )
    );
}

#[test]
fn a_set_is_a_list_of_its_items() {
    let params = json!([
        {"name": "thread", "schema": {"type": "string"}, "required": true},
        {"name": "labels", "schema": {"type": "array", "items": {"type": "string"}, "uniqueItems": true}},
    ]);

    let model = model(params, json!({})).unwrap();

    let labels = &model.methods[0].params[0];
    assert_eq!(labels.ty, Type::List(Box::new(Type::String)));
}

#[test]
fn a_tuple_takes_the_type_of_each_item() {
    let params = json!([
        {"name": "thread", "schema": {"type": "string"}, "required": true},
        {"name": "waits", "schema": {"type": "array", "items": [{"type": "integer"}, {"type": "string"}], "minItems": 2, "maxItems": 2}},
    ]);

    let model = model(params, json!({})).unwrap();

    let waits = &model.methods[0].params[0];
    assert_eq!(waits.ty, Type::Tuple(vec![Type::Integer, Type::String]));
}

fn case(cases: &[&str]) -> Value {
    let mut schemas = serde_json::Map::new();
    for case in cases {
        let (name, schema): (&str, Value) = match *case {
            "Named" => (
                "Named",
                json!({"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}),
            ),
            "Dated" => (
                "Dated",
                json!({"type": "object", "properties": {"at": {"type": "integer"}}, "required": ["at"]}),
            ),
            "Shape" => (
                "Shape",
                json!({"type": "object", "oneOf": [
                    {"type": "object", "properties": {"kind": {"type": "string", "const": "circle"}}, "required": ["kind"]},
                    {"type": "object", "properties": {"kind": {"type": "string", "const": "square"}}, "required": ["kind"]},
                ]}),
            ),
            other => panic!("no case {other}"),
        };
        schemas.insert(name.to_owned(), schema);
    }
    Value::Object(schemas)
}

fn with(mut schemas: Value, name: &str, schema: Value) -> Value {
    schemas[name] = schema;
    schemas
}

#[test]
fn a_branch_that_flattens_a_union_becomes_a_nested_union() {
    let schemas = with(
        case(&["Shape"]),
        "Drawing",
        json!({"oneOf": [
            {"type": "object", "allOf": [{"$ref": "#/components/schemas/Shape"}],
             "properties": {"type": {"type": "string", "const": "shape"}}, "required": ["type"]},
            {"type": "object", "properties": {"type": {"type": "string", "const": "text"}, "text": {"type": "string"}},
             "required": ["type", "text"]},
        ]}),
    );

    let model = model(post_params(), schemas).unwrap();

    let Body::Union(drawing) = body(&model, "Drawing") else {
        panic!("{:?}", body(&model, "Drawing"));
    };
    assert_eq!(
        drawing.members,
        [
            Type::Named("DrawingShape".into()),
            Type::Named("DrawingText".into())
        ]
    );
    assert_eq!(
        drawing.tag.as_ref().map(|tag| tag.field.as_str()),
        Some("type")
    );
    let Body::Union(shape) = body(&model, "DrawingShape") else {
        panic!("{:?}", body(&model, "DrawingShape"));
    };
    assert_eq!(
        shape.members,
        [
            Type::Named("DrawingShapeCircle".into()),
            Type::Named("DrawingShapeSquare".into())
        ]
    );
}

#[test]
fn an_object_that_flattens_several_records_takes_all_their_fields() {
    let schemas = with(
        case(&["Named", "Dated"]),
        "Entry",
        json!({
            "type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"],
            "allOf": [{"$ref": "#/components/schemas/Named"}, {"$ref": "#/components/schemas/Dated"}],
        }),
    );

    let model = model(post_params(), schemas).unwrap();

    let Body::Record(fields) = body(&model, "Entry") else {
        panic!("{:?}", body(&model, "Entry"));
    };
    let names: BTreeSet<&str> = fields.iter().map(|field| field.name.as_str()).collect();
    assert_eq!(names, BTreeSet::from(["at", "id", "name"]));
}

#[test]
fn a_union_with_members_that_are_no_objects_keeps_them_untagged() {
    let schemas = with(
        case(&["Named"]),
        "Maybe",
        json!({"anyOf": [
            {"$ref": "#/components/schemas/Named"}, {"type": "null"},
        ]}),
    );

    let model = model(post_params(), schemas).unwrap();

    assert_eq!(
        *body(&model, "Maybe"),
        Body::Union(Union {
            members: vec![Type::Named("Named".into()), Type::Null],
            tag: None,
        })
    );
}

#[test]
fn an_open_enum_is_its_known_names_or_any_other_string() {
    let schemas = json!({
        "Outcome": {"anyOf": [
            {"type": "string", "enum": ["deleted", "retained"]},
            {"type": "string", "not": {"enum": ["deleted", "retained"]}},
        ]},
    });

    let model = model(post_params(), schemas).unwrap();

    assert_eq!(
        *body(&model, "Outcome"),
        Body::Union(Union {
            members: vec![Type::Named("OutcomeKnown".into()), Type::String],
            tag: None,
        })
    );
    assert_eq!(
        *body(&model, "OutcomeKnown"),
        Body::Enum(vec!["deleted".into(), "retained".into()])
    );
}

#[test]
fn a_string_that_leaves_out_other_names_than_the_known_ones_is_refused() {
    let schemas = json!({
        "Outcome": {"anyOf": [
            {"type": "string", "enum": ["deleted", "retained"]},
            {"type": "string", "not": {"enum": ["deleted"]}},
        ]},
    });

    let error = model(post_params(), schemas).unwrap_err();

    assert_eq!(
        error,
        Error::new(
            "schema Outcome",
            "its schema uses `not`, which this generator does not read"
        )
    );
}

#[test]
fn tags_reuse_the_enum_of_their_name_when_it_holds_the_same_values() {
    let schemas = with(
        case(&["Shape"]),
        "ShapeKind",
        json!({"type": "string", "enum": ["square", "circle"]}),
    );

    let model = model(post_params(), schemas).unwrap();

    let Body::Union(shape) = body(&model, "Shape") else {
        panic!("{:?}", body(&model, "Shape"));
    };
    assert_eq!(
        shape.tag.as_ref().map(|tag| tag.values.as_str()),
        Some("ShapeKind")
    );
    assert!(
        !model.definitions.contains_key("ShapeKind2"),
        "{:?}",
        model.definitions.keys()
    );
}

#[test]
fn tags_take_the_next_free_name_when_another_enum_has_theirs() {
    let schemas = with(
        case(&["Shape"]),
        "ShapeKind",
        json!({"type": "string", "enum": ["triangle"]}),
    );

    let model = model(post_params(), schemas).unwrap();

    let Body::Union(shape) = body(&model, "Shape") else {
        panic!("{:?}", body(&model, "Shape"));
    };
    assert_eq!(
        shape.tag.as_ref().map(|tag| tag.values.as_str()),
        Some("ShapeKind2")
    );
    assert_eq!(
        *body(&model, "ShapeKind2"),
        Body::Enum(vec!["circle".into(), "square".into()])
    );
}
