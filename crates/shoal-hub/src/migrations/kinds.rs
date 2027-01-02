use anyhow::{Result, bail};
use rmpv::Value;

/// Revoked as of when the device joined, so its number frees after the quiet period that
/// began then.
pub(super) fn revoke_device(record: &mut Value) -> Result<()> {
    let Value::Map(fields) = record else {
        bail!("a hub member is no map");
    };
    let field = |name: &str| {
        (fields.iter())
            .find(|(field, _)| field.as_str() == Some(name))
            .map(|(_, value)| value.clone())
    };
    let device = field("kind").is_some_and(|kind| kind.as_str() == Some("device"));
    if !device || field("revoked_at").is_some() {
        return Ok(());
    }
    let joined_at = field("joined_at").unwrap_or(Value::Nil);
    fields.push((Value::from("revoked_at"), joined_at));
    Ok(())
}

/// Before claims said what they hold room for, only a CI job's claim was queued, and it held no room of its
/// own. A job's claim a crash cut off at `claimed` reads as a start's until
/// its grant is recorded, which gives it the job's work.
pub(super) fn claim_work(record: &mut Value) -> Result<()> {
    let fields = claim_fields(record)?;
    if has_field(fields, "work") {
        return Ok(());
    }
    let queued = (fields.iter())
        .any(|(key, value)| key.as_str() == Some("step") && value.as_str() == Some("queued"));
    let kind = if queued { "job" } else { "start" };
    let work = Value::Map(vec![(Value::from("kind"), Value::from(kind))]);
    fields.push((Value::from("work"), work));
    Ok(())
}

/// A rewrite leaves a field the
/// record holds already, as a record written in a later migration's shape
/// does.
fn claim_fields(record: &mut Value) -> Result<&mut Vec<(Value, Value)>> {
    match record {
        Value::Map(fields) => Ok(fields),
        _ => bail!("a pool claim is no map"),
    }
}

fn has_field(fields: &[(Value, Value)], name: &str) -> bool {
    (fields.iter()).any(|(key, _)| key.as_str() == Some(name))
}

/// The hub learns of an expired bid without an ID by its machine and space.
pub(super) fn expire_bid(record: &mut Value) -> Result<()> {
    let fields = claim_fields(record)?;
    if has_field(fields, "bid") {
        return Ok(());
    }
    fields.retain(|(key, _)| key.as_str() != Some("displaces"));
    for (key, value) in fields.iter_mut() {
        if key.as_str() == Some("step") && value.as_str() == Some("bidding") {
            *value = Value::from("expired");
        }
    }
    Ok(())
}

/// A call held before calls followed their spaces waits for its machine,
/// or goes to it while delivering.
pub(super) fn held_call_bound(record: &mut Value) -> Result<()> {
    let Value::Map(fields) = record else {
        bail!("a held call is no map");
    };
    if has_field(fields, "to") {
        return Ok(());
    }
    let mut take = |name: &str| {
        let at = (fields.iter()).position(|(field, _)| field.as_str() == Some(name));
        at.map(|at| fields.remove(at).1)
    };
    let Some(machine) = take("member_id") else {
        bail!("a held call names no machine");
    };
    let delivering = take("delivering").and_then(|delivering| delivering.as_bool());
    let bound = if delivering == Some(true) {
        "delivering"
    } else {
        "machine"
    };
    fields.push(("to".into(), Value::Map(vec![(bound.into(), machine)])));
    Ok(())
}

pub(super) fn known_parents(tree: &mut Value) -> Result<()> {
    let Value::Array(spaces) = field(tree, "spaces")? else {
        bail!("expected an array of spaces in the saved hub tree");
    };
    for space in spaces {
        let parent = field(space, "parent")?;
        if parent.is_nil() {
            *parent = Value::from(shoal_ids::space_ids::SpaceId::ROOT);
        }
    }
    Ok(())
}

/// Whether a stopped job's bound does not say which labels it belongs to.
pub(super) fn lacks_labels(bound: &Value) -> bool {
    bound["labels"].is_nil()
}

fn field<'a>(record: &'a mut Value, name: &str) -> Result<&'a mut Value> {
    let Value::Map(fields) = record else {
        bail!("expected a map containing {name} in the saved hub tree");
    };
    fields
        .iter_mut()
        .find(|(key, _)| key.as_str() == Some(name))
        .map(|(_, value)| value)
        .ok_or_else(|| anyhow::anyhow!("missing {name} in the saved hub tree"))
}

#[cfg(test)]
mod tests;
