use crate::paths::StateFiles;
use std::{
    fs::{self, File},
    os::unix::fs::FileExt,
};

use anyhow::{Context, Result};

use crate::{
    paths::Paths,
    process::identity::{self, Identity},
};

pub fn record(lock: &File) -> Result<()> {
    let owner = identity::capture(std::process::id())?.context("this process has no identity")?;
    lock.set_len(0)?;
    lock.write_all_at(&serde_json::to_vec(&owner)?, 0)?;
    Ok(())
}

pub fn owner(paths: &Paths) -> Option<Identity> {
    let recorded = fs::read(paths.daemon_lock()).ok()?;
    let owner = serde_json::from_slice(&recorded).ok()?;
    identity::alive(&owner).ok()?.then_some(owner)
}

#[cfg(test)]
pub(crate) mod tests;
