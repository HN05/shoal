use anyhow::{Result, bail};
use rmpv::Value;

/// Rewrite an in-chat alert mark to every agent the sender reached, which
/// named no members, as one to a set with none: the build that marked it
/// resolved its recipients only when the turn ended.
pub(super) fn every_agent_as_no_members(record: &mut Value) -> Result<()> {
    let Some(alert) = field(record, "alert") else {
        return Ok(());
    };
    let every_agent = field(alert, "to").is_some_and(|to| field(to, "all").is_some());
    if !every_agent {
        return Ok(());
    }
    set(
        alert,
        "to",
        map(&[("spaces", map(&[("spaces", Value::Array(Vec::new()))]))]),
    )?;
    let recipients = map(&[
        ("kind", Value::from("spaces")),
        ("spaces", Value::Array(Vec::new())),
    ]);
    set(alert, "recipients", recipients)
}

fn field<'a>(value: &'a mut Value, name: &str) -> Option<&'a mut Value> {
    let Value::Map(fields) = value else {
        return None;
    };
    (fields.iter_mut())
        .find(|(key, _)| key.as_str() == Some(name))
        .map(|(_, value)| value)
}

fn set(value: &mut Value, name: &str, to: Value) -> Result<()> {
    let Some(field) = field(value, name) else {
        bail!("an alert mark holds no {name}");
    };
    *field = to;
    Ok(())
}

fn map(fields: &[(&str, Value)]) -> Value {
    Value::Map(
        (fields.iter())
            .map(|(name, value)| (Value::from(*name), value.clone()))
            .collect(),
    )
}
