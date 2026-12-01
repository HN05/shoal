//! What a start's arguments alone refuse, before anything is looked up or
//! a picker opens.
use anyhow::{Result, ensure};

use crate::{cli::args::create::StartArgs, config::permissions::PermissionChange};

/// `KEY=mode` drops a value given before, and a new agent has none.
pub(super) fn ensure_nothing_dropped(args: &StartArgs) -> Result<()> {
    ensure!(
        PermissionChange::combined(&args.permissions)
            .dropped
            .is_empty(),
        "--permission KEY={} drops a value given before, and a new agent has none; leave the key out",
        crate::config::permissions::MODE_VALUE
    );
    Ok(())
}

#[cfg(test)]
mod tests;
