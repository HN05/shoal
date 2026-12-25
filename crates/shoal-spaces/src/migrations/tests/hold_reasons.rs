use anyhow::Result;
use serde_json::{Value, json};

use crate::migrations::hold_reasons::{access_hold, removed_access_holds};

fn rewritten(record: Value, rewrite: fn(&mut rmpv::Value) -> Result<()>) -> Result<Value> {
    let mut packed = packed(record);
    rewrite(&mut packed)?;
    Ok(unpacked(packed))
}

fn packed(value: Value) -> rmpv::Value {
    match value {
        Value::Null => rmpv::Value::Nil,
        Value::Bool(flag) => rmpv::Value::from(flag),
        Value::String(text) => rmpv::Value::from(text),
        Value::Array(items) => rmpv::Value::Array(items.into_iter().map(packed).collect()),
        Value::Object(fields) => rmpv::Value::Map(
            (fields.into_iter())
                .map(|(key, value)| (rmpv::Value::from(key), packed(value)))
                .collect(),
        ),
        Value::Number(number) => number.as_i64().map_or(rmpv::Value::Nil, rmpv::Value::from),
    }
}

fn unpacked(value: rmpv::Value) -> Value {
    match value {
        rmpv::Value::Boolean(flag) => Value::Bool(flag),
        rmpv::Value::String(text) => Value::from(text.into_str()),
        rmpv::Value::Array(items) => Value::Array(items.into_iter().map(unpacked).collect()),
        rmpv::Value::Map(fields) => Value::Object(
            (fields.into_iter())
                .map(|(key, value)| (key.as_str().unwrap_or_default().to_owned(), unpacked(value)))
                .collect(),
        ),
        _ => Value::Null,
    }
}

#[test]
fn a_held_access_becomes_a_hold_without_a_reason() -> Result<()> {
    let accesses = [
        json!({"space_id": "holder", "worktree_id": "held", "access": "write", "hold": true}),
        json!({"space_id": "holder", "worktree_id": "read", "access": "read", "hold": false}),
    ];
    let holds = (accesses.into_iter())
        .map(|access| Ok(rewritten(access, access_hold)?["hold"].clone()))
        .collect::<Result<Vec<_>>>()?;
    assert_eq!(holds, [json!({}), Value::Null]);
    Ok(())
}

#[test]
fn a_removed_worktree_keeps_each_hold_without_a_reason() -> Result<()> {
    let removed = json!({
        "worktree_id": "gone",
        "accesses": [
            {"space_id": "holder", "access": "write", "hold": true},
            {"space_id": "reader", "access": "read"},
        ],
    });
    let removed = rewritten(removed, removed_access_holds)?;
    let holds: Vec<&Value> = (removed["accesses"].as_array().unwrap().iter())
        .map(|access| &access["hold"])
        .collect();
    assert_eq!(holds, [&json!({}), &Value::Null], "{removed}");
    Ok(())
}
