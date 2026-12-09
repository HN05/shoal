//! The requests an agent's proxy kept after a limit refused them, one for
//! each execution and limit key, which the daemon sends again to probe the
//! limit. A directory only the user reads holds them, since a request
//! carries the agent's conversation, though never its credentials.
use std::{
    fs,
    io::{ErrorKind, Write as _},
    os::unix::fs::DirBuilderExt as _,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use sha2::{Digest as _, Sha256};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::executions::LimitKey;
use shoal_proxy::StoredRequest;

/// Keep `request`, which a limit of `key` refused for `execution`, in
/// `dir`, the state directory's [`crate::paths::StateFiles::refused_requests`],
/// in place of the one kept before.
pub fn keep(
    dir: &Path,
    execution: &ExecutionId,
    key: &LimitKey,
    request: &StoredRequest,
) -> Result<()> {
    let execution_dir = dir.join(execution.as_str());
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&execution_dir)
        .context("create the directory of refused requests")?;
    // A temporary file is the user's alone, and the rename leaves no
    // half-written request for the daemon to read.
    let mut file = tempfile::NamedTempFile::new_in(&execution_dir)?;
    serde_json::to_writer(&mut file, request)?;
    file.flush()?;
    file.persist(file_of(dir, execution, key))?;
    Ok(())
}

/// The request kept in `dir` for `execution` and `key`, if any.
pub fn read(dir: &Path, execution: &ExecutionId, key: &LimitKey) -> Result<Option<StoredRequest>> {
    let path = file_of(dir, execution, key);
    match fs::read(&path) {
        Ok(json) => Ok(Some(
            serde_json::from_slice(&json).with_context(|| format!("read {}", path.display()))?,
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

/// Whether `dir` keeps a request for `execution` and `key`.
pub fn kept(dir: &Path, execution: &ExecutionId, key: &LimitKey) -> bool {
    file_of(dir, execution, key).is_file()
}

/// Remove the requests of `key` that every execution kept, once its limit
/// lifted.
pub fn remove_key(dir: &Path, key: &LimitKey) -> Result<()> {
    for execution in executions(dir)? {
        remove_file(&file_of(dir, &execution, key))?;
    }
    Ok(())
}

/// Remove every request `execution` kept, once its records are gone.
pub fn remove_execution(dir: &Path, execution: &ExecutionId) -> Result<()> {
    match fs::remove_dir_all(dir.join(execution.as_str())) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// The executions that kept requests in `dir`.
pub fn executions(dir: &Path) -> Result<Vec<ExecutionId>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut executions = Vec::new();
    for entry in entries {
        if let Some(name) = entry?.file_name().to_str() {
            executions.push(ExecutionId::from(name.to_owned()));
        }
    }
    Ok(executions)
}

fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// The file of `execution`'s request of `key`, named by a hash of the key,
/// which may hold any text.
fn file_of(dir: &Path, execution: &ExecutionId, key: &LimitKey) -> PathBuf {
    let key = serde_json::to_vec(key).unwrap_or_default();
    let name = hex::encode(Sha256::digest(&key));
    dir.join(execution.as_str()).join(format!("{name}.json"))
}

#[cfg(test)]
mod tests;
