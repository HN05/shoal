//! Merges with `git merge-tree --write-tree`, which writes objects only,
//! never the index, worktree or refs.
use std::path::Path;

use anyhow::Result;

use super::version::{self, Release};

pub(crate) mod trial;

const WRITE_TREE: Release = (2, 38);

pub(crate) enum Merge {
    Clean(String),
    Conflicted(Vec<u8>),
}

impl Merge {
    fn into_tree(self) -> Option<String> {
        match self {
            Merge::Clean(stdout) => stdout.lines().next().map(str::to_owned),
            Merge::Conflicted(_) => None,
        }
    }
}

/// `git merge-tree --write-tree` with `args`, which exits 0 for a clean
/// merge and 1 for a conflicted one. Git also exits 1 for some failures,
/// such as a revision it cannot resolve, which print no tree ID: those, and
/// any other exit, are errors.
pub(crate) async fn write_tree(repo: &Path, args: &[&str]) -> Result<Merge> {
    let mut command = super::isolated_command_without_submodules(repo);
    command.args(["merge-tree", "--write-tree"]).args(args);
    run(command, WRITE_TREE).await
}

async fn run(command: tokio::process::Command, needed: Release) -> Result<Merge> {
    match super::bounded(command).capture().await {
        Ok(output) if output.status.code() == Some(1) && starts_with_tree_id(&output.stdout) => {
            Ok(Merge::Conflicted(output.stdout))
        }
        output => version::checked_output("git merge-tree", output, needed)
            .await
            .map(Merge::Clean),
    }
}

pub(crate) async fn merged_tree(repo: &Path, ours: &str, theirs: &str) -> Result<Option<String>> {
    let args = ["--no-messages", ours, theirs];
    Ok(write_tree(repo, &args).await?.into_tree())
}

pub(crate) enum Merged {
    Tree(String),
    Conflicts(String),
}

pub(crate) async fn merge(repo: &Path, ours: &str, theirs: &str) -> Result<Merged> {
    Ok(
        match write_tree(repo, &["--name-only", ours, theirs]).await? {
            Merge::Clean(stdout) => Merged::Tree(stdout.lines().next().unwrap_or_default().into()),
            Merge::Conflicted(stdout) => Merged::Conflicts(conflict_report(&stdout)),
        },
    )
}

fn conflict_report(stdout: &[u8]) -> String {
    let report = String::from_utf8_lossy(stdout);
    let report = report.split_once('\n').map_or("", |(_, rest)| rest);
    report.trim().to_owned()
}

pub(crate) async fn tree_of(repo: &Path, commit: &str) -> Result<String> {
    let tree = super::revision(repo, &format!("{commit}^{{tree}}"), super::run_isolated).await?;
    Ok(tree.trim().to_owned())
}

fn starts_with_tree_id(stdout: &[u8]) -> bool {
    let first = stdout.split(|&byte| matches!(byte, b'\n' | b'\0')).next();
    first.is_some_and(|id| matches!(id.len(), 40 | 64) && id.iter().all(u8::is_ascii_hexdigit))
}

#[cfg(test)]
mod tests;
