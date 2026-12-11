//! The Rust of the migrations that edit the daemon base's records where a
//! field edit cannot.
use anyhow::{Result, bail};
use rmpv::Value;

/// Give each run the key's runs `record` keeps an empty curve, unless it
/// has one: a run kept before runs kept their curves has none.
pub(super) fn add_empty_curves(record: &mut Value) -> Result<()> {
    let Value::Map(fields) = record else {
        bail!("a key's runs are no map");
    };
    let runs = fields
        .iter_mut()
        .find(|(name, _)| name.as_str() == Some("runs"));
    let Some((_, Value::Array(runs))) = runs else {
        bail!("a key's runs hold no array of runs");
    };
    for run in runs {
        let Value::Map(run) = run else {
            bail!("a run is no map");
        };
        if has_curve(run) {
            continue;
        }
        let curve = vec![
            (Value::from("step_seconds"), Value::from(0)),
            (Value::from("programs"), Value::Array(Vec::new())),
            (Value::from("steps"), Value::Array(Vec::new())),
        ];
        run.push((Value::from("curve"), Value::Map(curve)));
    }
    Ok(())
}

/// Whether the fields `fields` hold a curve.
fn has_curve(fields: &[(Value, Value)]) -> bool {
    fields
        .iter()
        .any(|(name, _)| name.as_str() == Some("curve"))
}
