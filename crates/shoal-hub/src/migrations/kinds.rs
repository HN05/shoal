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
