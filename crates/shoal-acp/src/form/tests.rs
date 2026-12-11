use agent_client_protocol::v1::schema::ElicitationSchema;
use serde_json::json;

use super::*;

fn form(schema: serde_json::Value) -> Option<Form> {
    let schema: ElicitationSchema = serde_json::from_value(schema).expect("a schema");
    Form::of(schema)
}

#[test]
fn each_kind_of_property_becomes_its_input() {
    let form = form(json!({"type": "object", "title": "Deploy", "properties": {
        "count": {"type": "integer", "minimum": 1, "default": 2},
        "notify": {"type": "boolean"},
        "region": {"type": "string", "oneOf": [{"const": "eu", "title": "Europe"}]},
        "size": {"type": "string", "enum": ["s", "m"], "default": "m"},
        "tags": {"type": "array", "items": {"type": "string", "enum": ["a", "b"]},
            "maxItems": 1},
        "why": {"type": "string", "title": "Reason", "description": "Say why", "maxLength": 50,
            "pattern": "^[a-z]+$", "format": "email"}},
        "required": ["why"]}));
    let form = form.expect("a form of known fields");
    assert_eq!(form.title.as_deref(), Some("Deploy"));
    let inputs: Vec<(&str, bool, &Input)> = (form.fields.iter())
        .map(|field| (field.key.as_str(), field.required, &field.input))
        .collect();
    let choice = |value: &str, title: &str| Choice {
        value: value.into(),
        title: title.into(),
    };
    assert_eq!(
        inputs,
        [
            (
                "count",
                false,
                &Input::Integer {
                    minimum: Some(1),
                    maximum: None,
                    default: Some(2)
                }
            ),
            ("notify", false, &Input::Boolean { default: None }),
            (
                "region",
                false,
                &Input::Choice {
                    options: vec![choice("eu", "Europe")],
                    default: None
                }
            ),
            (
                "size",
                false,
                &Input::Choice {
                    options: vec![choice("s", "s"), choice("m", "m")],
                    default: Some("m".into())
                }
            ),
            (
                "tags",
                false,
                &Input::Choices {
                    options: vec![choice("a", "a"), choice("b", "b")],
                    min_items: None,
                    max_items: Some(1),
                    default: vec![]
                }
            ),
            (
                "why",
                true,
                &Input::Text {
                    min_length: None,
                    max_length: Some(50),
                    pattern: Some("^[a-z]+$".into()),
                    email: true,
                    default: None
                }
            ),
        ]
    );
    let why = &form.fields[5];
    assert_eq!(why.title.as_deref(), Some("Reason"));
    assert_eq!(why.description.as_deref(), Some("Say why"));
}

#[test]
fn a_property_of_an_unknown_kind_leaves_no_form() {
    let schema = json!({"type": "object", "properties": {
        "why": {"type": "string"}, "file": {"type": "_upload"}}});
    assert_eq!(form(schema), None);
}

#[test]
fn values_become_the_answers_content() {
    let values = [
        ("a".to_owned(), Value::Text("x".into())),
        ("b".to_owned(), Value::Integer(2)),
        ("c".to_owned(), Value::Boolean(true)),
        ("d".to_owned(), Value::Texts(vec!["p".into()])),
    ];
    let content = serde_json::to_value(content(values.into())).expect("content serializes");
    assert_eq!(content, json!({"a": "x", "b": 2, "c": true, "d": ["p"]}));
}

#[test]
fn a_text_of_a_format_this_client_cannot_check_leaves_no_form() {
    let schema = json!({"type": "object", "properties": {
        "when": {"type": "string", "format": "date"}}});
    assert_eq!(form(schema), None);
}

#[test]
fn a_choice_offers_only_the_options_its_length_bounds_allow() {
    let schema = json!({"type": "object", "properties": {
        "size": {"type": "string", "enum": ["a", "abc"], "minLength": 3}}});
    let form = form(schema).expect("a form of known fields");
    let Input::Choice { options, .. } = &form.fields[0].input else {
        panic!("a choice: {form:?}");
    };
    let values: Vec<&str> = options.iter().map(|option| option.value.as_str()).collect();
    assert_eq!(values, ["abc"]);
}

#[test]
fn a_choice_constrained_by_a_pattern_leaves_no_form() {
    let schema = json!({"type": "object", "properties": {
        "size": {"type": "string", "enum": ["a", "b"], "pattern": "^a$"}}});
    assert_eq!(form(schema), None);
}
