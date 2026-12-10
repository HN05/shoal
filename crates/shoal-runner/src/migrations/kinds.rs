//! The Rust of the migrations that edit the runner's records where a field
//! edit cannot.
use anyhow::{Result, bail};
use rmpv::Value;

/// Give the claim `record` a curve without a sample, in the 10-second steps
/// of a job's curve, unless it has one: a claim made before claims kept
/// their curves has none.
pub(super) fn add_empty_curve(record: &mut Value) -> Result<()> {
    let Value::Map(fields) = record else {
        bail!("a claim is no map");
    };
    if fields
        .iter()
        .any(|(name, _)| name.as_str() == Some("curve"))
    {
        return Ok(());
    }
    let curve = vec![
        (Value::from("step_seconds"), Value::from(10)),
        (Value::from("steps"), Value::Array(Vec::new())),
        (Value::from("read_ms"), Value::from(0)),
    ];
    fields.push((Value::from("curve"), Value::Map(curve)));
    Ok(())
}
