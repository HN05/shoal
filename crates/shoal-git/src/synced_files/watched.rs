//! Which changed paths a copy syncs, so changes to others start no round.
use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::Result;

use crate::fsutil::off_runtime;
use crate::{bounded, isolated_command, left_out};

/// Those of `paths`, relative to `worktree`, that neither Git ignores nor a
/// cache tag marks as build output.
pub async fn syncable(worktree: &Path, paths: Vec<String>) -> Result<Vec<String>> {
    let root = worktree.to_owned();
    let paths = off_runtime::run(move || {
        let mut tagged = HashMap::new();
        Ok(paths
            .into_iter()
            .filter(|path| !left_out::in_cache_dir(&root, path, &mut tagged))
            .collect::<Vec<_>>())
    })
    .await?;
    if paths.is_empty() {
        return Ok(paths);
    }
    let ignored = ignored(worktree, &paths).await?;
    Ok(paths
        .into_iter()
        .filter(|path| !ignored.contains(path))
        .collect())
}

/// Tracked files are never ignored, as Git syncs them whatever the
/// patterns say.
async fn ignored(worktree: &Path, paths: &[String]) -> Result<HashSet<String>> {
    let listed: Vec<u8> = (paths.iter())
        .flat_map(|path| [path.as_bytes(), b"\0"])
        .flatten()
        .copied()
        .collect();
    let mut command = isolated_command(worktree);
    command.args(["check-ignore", "-z", "--stdin"]);
    let output = bounded(command).input(listed).capture().await;
    // Git answers 1 when it ignores none of them.
    if let Ok(output) = &output
        && output.status.code() == Some(1)
    {
        return Ok(HashSet::new());
    }
    let ignored = shoal_subprocess::checked_output("git check-ignore", output)?;
    Ok(ignored.split_terminator('\0').map(str::to_owned).collect())
}

#[cfg(test)]
mod tests;
