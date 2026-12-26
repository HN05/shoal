//! The file a runner writes a handed run's result to before it reports it,
//! so that a daemon that missed the report still learns how the run ended.
use std::{io, path::Path};

use anyhow::{Context as _, Result};
use shoal_protocol::handed_runs::RunResult;

use crate::fsutil::atomic::{Permissions, ReplaceOptions, replace_atomically};

/// Write `result` to `path`, whole or not at all.
pub fn write(path: &Path, result: RunResult) -> Result<()> {
    let options = ReplaceOptions {
        permissions: Permissions::Temporary,
        sync: true,
    };
    replace_atomically(path, &serde_json::to_vec(&result)?, options)
        .with_context(|| format!("write the run's result to {}", path.display()))
}

/// The result written to `path`, or none where nothing was.
pub fn read(path: &Path) -> Result<Option<RunResult>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let result = serde_json::from_slice(&bytes)
        .with_context(|| format!("read the run's result in {}", path.display()))?;
    Ok(Some(result))
}

#[cfg(test)]
mod tests;
