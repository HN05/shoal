use anyhow::{Result, bail};
use rmpv::Value;

pub(super) fn access_hold(record: &mut Value) -> Result<()> {
    hold_of(record)
}

pub(super) fn removed_access_holds(record: &mut Value) -> Result<()> {
    let Value::Map(fields) = record else {
        bail!("a worktree removal record is no map");
    };
    let accesses = (fields.iter_mut()).find(|(key, _)| key.as_str() == Some("accesses"));
    let Some((_, Value::Array(accesses))) = accesses else {
        return Ok(());
    };
    accesses.iter_mut().try_for_each(hold_of)
}

fn hold_of(access: &mut Value) -> Result<()> {
    let Value::Map(fields) = access else {
        bail!("a worktree access is no map");
    };
    let Some(at) = (fields.iter()).position(|(key, _)| key.as_str() == Some("hold")) else {
        return Ok(());
    };
    match fields[at].1.as_bool() {
        Some(true) => fields[at].1 = Value::Map(Vec::new()),
        Some(false) => {
            fields.remove(at);
        }
        None => {}
    }
    Ok(())
}
