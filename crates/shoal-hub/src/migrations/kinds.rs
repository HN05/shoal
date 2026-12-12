use anyhow::{Result, bail};
use rmpv::Value;

/// Have the pool claim `record` say its bid displaces nothing: a claim kept
/// before bids said so counts as a bid in free room.
pub(super) fn unbid_claim(record: &mut Value) -> Result<()> {
    let fields = claim_fields(record)?;
    if !has_field(fields, "displaces") {
        fields.push((Value::from("displaces"), Value::from(false)));
    }
    Ok(())
}

/// Revoke the member `record` when a pairing code joined it as a device,
/// as of when it joined, so its number frees after the quiet period that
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

/// Have the pool claim `record` say what it holds room for: before claims
/// said so, only a CI job's claim was queued, and it held no room of its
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

/// The fields of the pool claim `record`. A rewrite leaves a field the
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
