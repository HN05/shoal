use anyhow::{Result, bail};
use rmpv::Value;

/// Drops the model and agent tool a conversion's record carried, which
/// conversions no longer change. A move's `carrying` names what it takes and
/// stays.
pub(super) fn drop_from_conversions(operation: &mut Value) -> Result<()> {
    let Value::Map(fields) = operation else {
        bail!("a space operation is no map");
    };
    let kind = (fields.iter())
        .find(|(key, _)| key.as_str() == Some("kind"))
        .and_then(|(_, kind)| kind.as_str());
    if !matches!(kind, Some("to_workspace" | "to_chat")) {
        return Ok(());
    }
    let record = (fields.iter_mut()).find(|(key, _)| key.as_str() == Some("record"));
    if let Some((_, Value::Map(record))) = record {
        record.retain(|(key, _)| key.as_str() != Some("carrying"));
    }
    Ok(())
}
