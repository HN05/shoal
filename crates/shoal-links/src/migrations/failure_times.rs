use anyhow::{Context, Result, bail};
use rmpv::Value;

pub(super) fn keep_failure_times(record: &mut Value) -> Result<()> {
    let Value::Map(fields) = record else {
        bail!("a snapshot is no map");
    };
    let Some((_, Value::Map(reported))) =
        (fields.iter_mut()).find(|(name, _)| name.as_str() == Some("reported"))
    else {
        return Ok(());
    };
    for (source, failure) in reported {
        let at = (failure.as_map().into_iter().flatten())
            .find(|(name, _)| name.as_str() == Some("at"))
            .map(|(_, at)| at.clone())
            .with_context(|| format!("the failure of {source} has no time"))?;
        *failure = at;
    }
    Ok(())
}
