use anyhow::{Result, bail};
use rmpv::Value;

/// Have the pool claim `record` say its bid displaces nothing: a claim kept
/// before bids said so counts as a bid in free room.
pub(super) fn unbid_claim(record: &mut Value) -> Result<()> {
    let Value::Map(fields) = record else {
        bail!("a pool claim is no map");
    };
    fields.push((Value::from("displaces"), Value::from(false)));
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
