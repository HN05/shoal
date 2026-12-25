use anyhow::{Result, bail};
use rmpv::Value;

pub(super) fn forget_repository_seed_build(record: &mut Value) -> Result<()> {
    let Value::Map(fields) = record else {
        bail!("a recorded wait is no map");
    };
    let run = fields
        .iter_mut()
        .find(|(key, _)| key.as_str() == Some("run"));
    if let Some((_, run)) = run
        && run.as_str() == Some("seed_build")
    {
        *run = Value::Nil;
    }
    Ok(())
}
