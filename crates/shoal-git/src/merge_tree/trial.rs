//! Merges that report what a merge would do for background checks. They run
//! no merge driver the repository configures and write nothing in a worktree.
//! See "Trial merges" in `docs/design/git.md`.
use std::path::Path;

use anyhow::{Context, Result};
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
    written(driverless(repo).await?, target, args).await
}

/// A Git command in `repo`'s common directory that runs none of the merge
/// drivers the repository configures.
pub(crate) async fn driverless(repo: &Path) -> Result<Command> {
    let common = crate::common_dir(repo).await?;
    let mut command = crate::isolated_command_without_submodules(&common);
    replace_external_drivers(&mut command, &common).await?;
    Ok(command)
}

async fn written(mut git: Command, target: &str, args: &[&str]) -> Result<Merge> {
    git.arg(format!("--attr-source={target}"))
        .args(["merge-tree", "--write-tree"])
        .args(args);
    super::run(git, ATTR_SOURCE).await
}

pub(crate) async fn merged_tree(repo: &Path, target: &str, head: &str) -> Result<Option<String>> {
    let args = ["--no-messages", target, head];
    Ok(write_tree(repo, target, &args).await?.into_tree())
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Merged {
    Tree(String),
    Conflicts(Vec<String>),
}

/// The trial merge of `revisions`, as `git merge-tree` takes them, by `git`
/// with attributes from `target`: its tree, or the paths that conflict.
pub(crate) async fn merge(git: Command, target: &str, revisions: &[&str]) -> Result<Merged> {
    let args = [&["--name-only", "--no-messages", "-z"], revisions].concat();
    Ok(match written(git, target, &args).await? {
        Merge::Clean(stdout) => Merged::Tree(stdout.trim_end_matches(['\0', '\n']).to_owned()),
        Merge::Conflicted(stdout) => Merged::Conflicts(conflicted_paths(stdout)?),
    })
}

/// The paths after the tree ID that a `-z` merge prints first.
fn conflicted_paths(stdout: Vec<u8>) -> Result<Vec<String>> {
    let stdout = String::from_utf8(stdout).context("Git paths are not UTF-8")?;
    Ok((stdout.split('\0').skip(1))
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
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
