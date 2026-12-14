use std::path::Path;

use anyhow::Result;
use shoal_refs::CommitId;

use super::{
    isolated_command_without_submodules, run_isolated, run_without_submodules,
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

pub async fn matches(worktree: &Path, snapshot: &str) -> Result<bool> {
    let tree = TemporaryIndex::copy_of(worktree).await?.tree().await?;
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
/// stay; [`ignored_collisions`] finds those the rewind would replace.
pub async fn rewind(worktree: &Path, head: &str, snapshot: &str) -> Result<()> {
    run_without_submodules(worktree, &["clean", "--quiet", "--force", "-d", "--", ":/"]).await?;
    run_without_submodules(worktree, &["reset", "--quiet", "--hard", head, "--"]).await?;
    if snapshot != head {
        apply(worktree, snapshot).await?;
    }
    Ok(())
}

/// Rewinding to them would delete or overwrite those files, and no
/// checkpoint keeps ignored files.
pub async fn ignored_collisions(
    worktree: &Path,
    head: &str,
    snapshot: &str,
) -> Result<Vec<String>> {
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
    ignored_among(worktree, paths).await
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

const DEFAULT_PRUNE_EXPIRE: &str = "2.weeks.ago";

/// Delete the unreachable loose objects older than the repository's
/// `gc.pruneExpire`, as its own gc would, such as those of deleted
/// checkpoints; none when it is `never`. Packed ones stay until that gc.
pub async fn prune_unreachable(repo: &Path, interrupt: impl Future<Output = ()>) -> Result<bool> {
    let expire = run_isolated(
        repo,
        &[
            "config",
            "--default",
            DEFAULT_PRUNE_EXPIRE,
            "--get",
            "gc.pruneExpire",
        ],
    )
    .await?;
    let expire = expire.trim();
    if expire.eq_ignore_ascii_case("never") {
        return Ok(true);
    }
    let mut command = super::isolated_command(repo);
    command.args(["prune", &format!("--expire={expire}")]);
    Ok(super::bounded(command)
        .checked_until(interrupt)
        .await?
        .is_some())
}

#[cfg(test)]
mod tests;
