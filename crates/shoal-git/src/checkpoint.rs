use std::path::Path;

use anyhow::Result;
use shoal_refs::CommitId;
use tokio::process::Command;

use super::{
    isolated_command_without_submodules, left_out, run_isolated, run_without_submodules,
    temporary_index::TemporaryIndex,
};

pub mod prune;
mod snapshot;
pub use snapshot::{Files, Snapshot, files_state, snapshot};
mod unsaved;
pub use unsaved::unsaved_bytes;

const REFS: &str = "refs/shoal/checkpoints/";

/// The ref that keeps a checkpoint's commit reachable. It is named by the
/// commit, so whichever checkpoints keep that commit own it.
pub fn reference(commit: &CommitId) -> String {
    format!("{REFS}{commit}")
}

pub async fn saved_refs(repo: &Path) -> Result<Vec<(String, CommitId)>> {
    refs(repo, REFS).await
}

async fn refs(repo: &Path, prefix: &str) -> Result<Vec<(String, CommitId)>> {
    let refs = super::refs::list(repo, &[prefix]).await?;
    Ok(refs
        .into_iter()
        .map(|reference| (reference.name, reference.object.into()))
        .collect())
}

/// A worktree with an untracked file too large for any snapshot never
/// matches, since `snapshot` cannot hold that file.
pub async fn matches(worktree: &Path, snapshot: &str) -> Result<bool> {
    let index = TemporaryIndex::copy_of(worktree).await?;
    let (tree, left_out) = index.tree_leaving_out().await?;
    if !left_out.large_files.is_empty() {
        return Ok(false);
    }
    let kept = super::revision(worktree, &format!("{snapshot}^{{tree}}"), run_isolated).await?;
    Ok(tree == kept.trim())
}

pub async fn index_tree(worktree: &Path) -> Result<String> {
    let tree = TemporaryIndex::copy_of(worktree)
        .await?
        .run(&["write-tree"])
        .await?;
    Ok(tree.trim().to_owned())
}

pub async fn same_files(repo: &Path, first: &str, second: &str) -> Result<bool> {
    let trees = run_isolated(
        repo,
        &[
            "rev-parse",
            &format!("{first}^{{tree}}"),
            &format!("{second}^{{tree}}"),
        ],
    )
    .await?;
    let mut trees = trees.lines();
    Ok(trees.next() == trees.next())
}

pub async fn apply(worktree: &Path, snapshot: &str) -> Result<()> {
    let mut command = isolated_command_without_submodules(worktree);
    command.args([
        "restore",
        &format!("--source={snapshot}"),
        "--worktree",
        "--",
        ":/",
    ]);
    super::output(command).await?;
    Ok(())
}

/// Untracked files are cleaned under the
/// current ignore rules, before the reset can change them, so ignored files
/// and those no snapshot keeps stay; [`unkept_collisions`] finds those the
/// rewind would replace.
pub async fn rewind(worktree: &Path, head: &str, snapshot: &str) -> Result<()> {
    clean_unsaved(worktree).await?;
    run_without_submodules(worktree, &["reset", "--quiet", "--hard", head, "--"]).await?;
    if snapshot != head {
        apply(worktree, snapshot).await?;
    }
    Ok(())
}

async fn clean_unsaved(worktree: &Path) -> Result<()> {
    let left_out = left_out::untracked(worktree, git_in(worktree))
        .await?
        .left_out;
    let mut args = vec!["clean", "--quiet", "--force", "-d"];
    let patterns = left_out::ignore_patterns(&left_out);
    for pattern in &patterns {
        args.extend(["-e", pattern]);
    }
    args.extend(["--", ":/"]);
    run_without_submodules(worktree, &args).await?;
    Ok(())
}

/// The untracked files no checkpoint holds, since each is too large for a
/// snapshot.
pub async fn large_untracked_files(worktree: &Path) -> Result<Vec<String>> {
    let untracked = left_out::untracked(worktree, git_in(worktree)).await?;
    Ok(untracked.left_out.large_files)
}

/// The paths of `head` and `snapshot` whose files a rewind to them would
/// delete or overwrite although no checkpoint keeps them: ignored files and
/// untracked ones too large for a snapshot.
pub async fn unkept_collisions(worktree: &Path, head: &str, snapshot: &str) -> Result<Vec<String>> {
    let mut paths = std::collections::BTreeSet::new();
    for commit in [head, snapshot] {
        let tree = run_isolated(
            worktree,
            &["ls-tree", "-r", "-z", "--name-only", commit, "--"],
        )
        .await?;
        paths.extend(
            tree.split('\0')
                .filter(|path| !path.is_empty())
                .map(str::to_owned),
        );
    }
    let large_files = large_untracked_files(worktree).await?;
    let ignores_case = super::config::ignores_case(worktree).await?;
    let (large, rest): (Vec<_>, Vec<_>) = paths
        .into_iter()
        .partition(|path| (large_files.iter()).any(|large| collides(large, path, ignores_case)));
    let mut collisions = ignored_among(worktree, rest).await?;
    collisions.extend(large);
    Ok(collisions)
}

fn git_in(worktree: &Path) -> impl Fn(&[&str]) -> Command + '_ {
    move |args| {
        let mut command = isolated_command_without_submodules(worktree);
        command.args(args);
        command
    }
}

pub(crate) async fn ignored_among(
    worktree: &Path,
    paths: impl IntoIterator<Item = String>,
) -> Result<Vec<String>> {
    let ignored = run_isolated(
        worktree,
        &[
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ],
    )
    .await?;
    let ignored: Vec<&str> = ignored
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(|path| path.trim_end_matches('/'))
        .collect();
    let ignores_case = super::config::ignores_case(worktree).await?;
    Ok(paths
        .into_iter()
        .filter(|path| (ignored.iter()).any(|ignored| collides(ignored, path, ignores_case)))
        .collect())
}

pub(crate) fn collides(first: &str, second: &str, ignores_case: bool) -> bool {
    let (first, second) = match ignores_case {
        true => (first.to_lowercase(), second.to_lowercase()),
        false => (first.to_owned(), second.to_owned()),
    };
    let inside = |outer: &str, inner: &str| {
        inner == outer
            || inner
                .strip_prefix(outer)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    inside(&first, &second) || inside(&second, &first)
}

pub async fn save(repo: &Path, reference: &str, commit: &CommitId) -> Result<()> {
    run_isolated(repo, &["update-ref", reference, commit.as_str()]).await?;
    Ok(())
}

/// `false` when `reference` names another commit by then. A missing ref
/// counts as deleted.
pub async fn delete_at(repo: &Path, reference: &str, commit: &CommitId) -> Result<bool> {
    let deleted = run_isolated(repo, &["update-ref", "-d", reference, commit.as_str()]).await;
    if deleted.is_ok() || !super::ref_exists(repo, reference).await? {
        return Ok(true);
    }
    let current = super::verify_revision(repo, reference, run_isolated).await?;
    if *commit != current.trim() {
        return Ok(false);
    }
    deleted.map(|_| true)
}

#[cfg(test)]
mod tests;
