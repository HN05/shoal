use anyhow::{Result, bail};
use rmpv::Value;

/// Name the `setup` mode of the failed launch `record` as `worker` when it
/// has a repository, where `repo setup` started it, and as `configure`
/// when it has none, where `config setup` did.
pub(super) fn failed_launch(record: &mut Value) -> Result<()> {
    let Value::Map(fields) = record else {
        bail!("a failed launch is no map");
    };
    let field = |name: &str| {
        fields
            .iter()
            .position(|(key, _)| key.as_str() == Some(name))
    };
    let has_repository =
        field("repository_id").is_some_and(|at| !matches!(fields[at].1, Value::Nil));
    let Some(mode) = field("mode") else {
        return Ok(());
    };
    if fields[mode].1.as_str() == Some("setup") {
        let to = if has_repository {
            "worker"
        } else {
            "configure"
        };
        fields[mode].1 = Value::from(to);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
