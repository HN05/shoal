use anyhow::{Result, bail};
use rmpv::Value;

/// Clear the run of the recorded wait `record` where it names a CI job
/// without its labels.
pub(super) fn forget_unlabelled_run(record: &mut Value) -> Result<()> {
    let Value::Map(fields) = record else {
        bail!("a recorded wait is no map");
    };
    let run = (fields.iter_mut()).find(|(name, _)| name.as_str() == Some("run"));
    if let Some((_, run)) = run
        && run["ci_job"].is_map()
        && run["ci_job"]["labels"].is_nil()
    {
        *run = Value::Nil;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
