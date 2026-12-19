//! Merges that report what a merge would do for background checks. They run
//! no merge driver the repository configures and write nothing in a worktree.
//! See "Trial merges" in `docs/design/git.md`.
use std::path::Path;

use anyhow::Result;
use tokio::process::Command;

use super::Merge;
use crate::version::Release;

const ATTR_SOURCE: Release = (2, 40);

const TEXT_MERGE_ENV: &str = "SHOAL_TRIAL_MERGE_DRIVER";
/// A driver exits 0 for a clean merge and leaves its result in `%A`, as
/// `git merge-file` does.
const TEXT_MERGE: &str = "git merge-file --marker-size=%L %A %O %B";

/// `git merge-tree --write-tree` of `args`, with attributes from `target`.
/// Revisions resolve in the common directory, where `HEAD` is the main
/// checkout's.
pub(crate) async fn write_tree(repo: &Path, target: &str, args: &[&str]) -> Result<Merge> {
    let common = crate::common_dir(repo).await?;
    let mut command = crate::isolated_command_without_submodules(&common);
    replace_external_drivers(&mut command, &common).await?;
    command
        .arg(format!("--attr-source={target}"))
        .args(["merge-tree", "--write-tree"])
        .args(args);
    super::run(command, ATTR_SOURCE).await
}

pub(crate) async fn merged_tree(repo: &Path, target: &str, head: &str) -> Result<Option<String>> {
    let args = ["--no-messages", target, head];
    Ok(write_tree(repo, target, &args).await?.into_tree())
}

/// `--config-env` takes the last `=` as the separator, so a driver's name
/// may hold one.
async fn replace_external_drivers(command: &mut Command, common: &Path) -> Result<()> {
    for name in external_drivers(common).await? {
        command.arg(format!("--config-env={name}={TEXT_MERGE_ENV}"));
    }
    command.env(TEXT_MERGE_ENV, TEXT_MERGE);
    Ok(())
}

/// The `merge.<driver>.driver` keys of the config Git reads in `common`.
async fn external_drivers(common: &Path) -> Result<Vec<String>> {
    let mut command = crate::isolated_command(common);
    let keys = r"^merge\..*\.driver$";
    command.args(["config", "-z", "--name-only", "--get-regexp", keys]);
    // `git config` exits 1 when no key matches.
    let names = crate::output_unless(command, 1).await?.unwrap_or_default();
    Ok(names
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

#[cfg(test)]
mod tests;
