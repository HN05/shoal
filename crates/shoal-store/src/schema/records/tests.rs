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
fn a_removal_takes_the_value_out_of_arrays_and_drops_the_field_that_is_it() -> Result<()> {
    let remove = field("notes", &["keys"], FieldChange::Remove("gone"));
    let keys = |value: Value| record(&[("keys", value), ("name", Value::from("gone"))]);
    let array = |items: &[&str]| Value::Array(items.iter().map(|item| (*item).into()).collect());
    let without = record(&[("name", Value::from("gone"))]);
    for (before, after) in [
        (keys(array(&["gone", "kept"])), keys(array(&["kept"]))),
        (keys(Value::from("gone")), without.clone()),
        (keys(Value::from("kept")), keys(Value::from("kept"))),
        (without.clone(), without),
    ] {
        let mut edited = before;
        remove.make(&mut edited)?;
        assert_eq!(edited, after);
    }
    Ok(())
}

#[test]
fn a_rename_onto_a_field_the_record_holds_fails() {
    let mut value = record(&[("a", Value::from(1)), ("b", Value::from(2))]);
    let rename = field("notes", &["a"], FieldChange::Rename("b"));
    assert!(rename.make(&mut value).is_err());
}

#[test]
fn a_discard_removes_the_records_it_picks() -> Result<()> {
    let packed = |target: &str| -> Result<Vec<u8>> {
        let mut body = Vec::new();
        rmpv::encode::write_value(&mut body, &record(&[("target", Value::from(target))]))?;
        Ok(body)
    };
    let mut records = BTreeMap::from([
        (Key::new("a"), packed("hold/review")?),
        (Key::new("b"), packed("port/hold")?),
    ]);
    let discard = RecordEdit::Discard {
        kind: "notes",
        discards: |record| record["target"].as_str() == Some("hold/review"),
    };
    migrate_records(&mut records, &[&discard])?;
    assert_eq!(
        records,
        BTreeMap::from([(Key::new("b"), packed("port/hold")?)])
    );
    Ok(())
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

fn counted(sources: &Sources<'_>) -> Result<Vec<(Key, serde_json::Value)>> {
    let notes = sources.records("notes")?;
    let count = serde_json::json!({ "notes": notes.len(), "first": notes[0]["text"] });
    Ok(vec![(Key::new("all"), count)])
}

#[test]
fn a_derivation_makes_its_kind_from_the_records_of_others() -> Result<()> {
    let note = rmp_serde::to_vec_named(&serde_json::json!({ "text": "Hello" }))?;
    let mut records = BTreeMap::from([(
        "notes".to_owned(),
        BTreeMap::from([(Key::new("a"), note.clone()), (Key::new("b"), note)]),
    )]);
    derive_all(&mut records, &[("counts", counted)])?;
    let made: serde_json::Value = rmp_serde::from_slice(&records["counts"][&Key::new("all")])?;
    assert_eq!(made, serde_json::json!({ "notes": 2, "first": "Hello" }));
    Ok(())
}

#[test]
fn a_kind_listed_twice_is_refused() {
    let kinds = crate::test_kinds::SCHEMAS[0].kinds;
    let twice = [kinds, &kinds[..1]].concat();
    let kept = || Kept {
        sequence: crate::log::Sequence::START,
        versions: BTreeMap::new(),
        records: BTreeMap::new(),
    };

    migrate(&mut kept(), kinds).unwrap();
    let refused = migrate(&mut kept(), &twice).unwrap_err().to_string();

    assert!(refused.contains(kinds[0].name()), "{refused}");
}
