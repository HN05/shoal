use rmpv::Value;

use super::*;

fn record(fields: &[(&str, Value)]) -> Value {
    Value::Map(
        (fields.iter())
            .map(|(name, value)| (Value::from(*name), value.clone()))
            .collect(),
    )
}

fn field(kind: &'static str, path: &'static [&'static str], change: FieldChange) -> RecordEdit {
    RecordEdit::Field { kind, path, change }
}

#[test]
fn field_edits_rename_drop_and_rename_values_through_arrays() -> Result<()> {
    let part = |size: i64| record(&[("size", Value::from(size))]);
    let mut value = record(&[
        ("legacy", Value::from(true)),
        (
            "kinds",
            Value::Array(vec![Value::from("old"), Value::from("kept")]),
        ),
        ("parts", Value::Array(vec![part(1), part(2)])),
    ]);
    for edit in [
        field("notes", &["legacy"], FieldChange::Drop),
        field(
            "notes",
            &["kinds"],
            FieldChange::Value {
                from: "old",
                to: "new",
            },
        ),
        field(
            "notes",
            &["parts", EACH, "size"],
            FieldChange::Rename("bytes"),
        ),
        field("notes", &["absent"], FieldChange::Rename("present")),
    ] {
        edit.make(&mut value)?;
    }
    let bytes = |size: i64| record(&[("bytes", Value::from(size))]);
    let expected = record(&[
        (
            "kinds",
            Value::Array(vec![Value::from("new"), Value::from("kept")]),
        ),
        ("parts", Value::Array(vec![bytes(1), bytes(2)])),
    ]);
    assert_eq!(value, expected);
    Ok(())
}

#[test]
fn an_insert_adds_the_field_where_its_map_lacks_it() -> Result<()> {
    let limits = |fields: &[(&str, Value)]| record(&[("limits", record(fields))]);
    let insert = field(
        "notes",
        &["limits", "skills"],
        FieldChange::Insert(r#"{"from": "mode", "value": "deny"}"#),
    );
    let mut lacking = limits(&[("push", Value::from("direct"))]);
    insert.make(&mut lacking)?;
    let filled = record(&[
        ("from", Value::from("mode")),
        ("value", Value::from("deny")),
    ]);
    assert_eq!(
        lacking,
        limits(&[("push", Value::from("direct")), ("skills", filled)])
    );
    let mut holding = limits(&[("skills", Value::from("direct"))]);
    insert.make(&mut holding)?;
    assert_eq!(holding, limits(&[("skills", Value::from("direct"))]));
    Ok(())
}

#[test]
fn a_copy_adds_the_field_where_the_map_holds_its_source() -> Result<()> {
    let source = |fields: &[(&str, Value)]| record(&[("source", record(fields))]);
    let copy = field("notes", &["source", "id"], FieldChange::Copy("name"));
    let mut named = source(&[("name", Value::from("core"))]);
    let mut unnamed = source(&[("kind", Value::from("manual"))]);
    copy.make(&mut named)?;
    copy.make(&mut unnamed)?;
    let core = Value::from("core");
    assert_eq!(named, source(&[("name", core.clone()), ("id", core)]));
    assert_eq!(unnamed, source(&[("kind", Value::from("manual"))]));
    let mut held = source(&[("name", Value::from("core")), ("id", Value::from("x"))]);
    let error = copy.make(&mut held).unwrap_err();
    assert!(error.to_string().contains("both name and id"), "{error:#}");
    Ok(())
}

#[test]
fn a_rename_onto_a_field_the_record_holds_fails() {
    let mut value = record(&[("a", Value::from(1)), ("b", Value::from(2))]);
    let rename = field("notes", &["a"], FieldChange::Rename("b"));
    assert!(rename.make(&mut value).is_err());
}

static SCHEMA: Schema = Schema {
    name: "edits",
    package: "crates/shoal-store",
    version: 3,
    floor: 1,
    migrations: &[
        (
            2,
            "",
            Some(Step::Records(&[RecordEdit::Field {
                kind: "notes",
                path: &["a"],
                change: FieldChange::Rename("b"),
            }])),
        ),
        (
            3,
            "",
            Some(Step::Records(&[RecordEdit::Field {
                kind: "others",
                path: &["b"],
                change: FieldChange::Drop,
            }])),
        ),
    ],
    rebuilds: &[],
    generated: "",
    kinds: &[],
    table_references: &[],
};

#[test]
fn a_kind_takes_the_edits_of_its_own_after_its_snapshot_version() {
    let kinds = |after| -> Vec<_> {
        (edits_after(&SCHEMA, "notes", after).iter())
            .map(|edit| edit.kind())
            .collect()
    };
    assert_eq!(kinds(None), ["notes"]);
    assert_eq!(kinds(Some(1)), ["notes"]);
    assert!(kinds(Some(2)).is_empty());
}
