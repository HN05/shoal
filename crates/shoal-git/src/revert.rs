//! Undo a merged PR's merge on a worktree's branch with `git revert`.
use std::{collections::BTreeMap, ffi::OsString, path::Path};

use anyhow::{Context, Result, ensure};
use shoal_refs::CommitId;

/// The merged PR's facts that tell what its merge left on the base branch.
pub struct Merged<'a> {
    /// The commit the merge left at the tip of the base branch.
    pub merge_commit: &'a CommitId,
    /// The commit the PR's head branch pointed to when it merged.
    pub head: &'a CommitId,
    /// The PR's own commits.
    pub commits: &'a [CommitId],
    /// Where `origin` keeps the PR's head, when the forge keeps it.
    pub head_ref: Option<&'a str>,
}

/// What a PR's merge left on its base branch, and so what undoes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Merge {
    /// A merge commit, reverted against its first parent.
    Commit(CommitId),
    /// The commits the merge added, newest first: a squashed commit, or the
    /// PR's commits rebased or fast-forwarded onto the base.
    Commits(Vec<CommitId>),
}

impl Merge {
    /// How the PR merged, established from the commits rather than assumed,
    /// so a revert never undoes anything but the PR: a merge commit brings
    /// in the PR head's tree as a later parent; a rebase leaves copies of the
    /// PR's commits, with their patches, as the base's latest first-parent
    /// commits; a squash leaves one commit whose tree is the PR's head merged
    /// onto its parent. Anything else is refused.
    pub async fn of(repo: &Path, merged: &Merged<'_>) -> Result<Self> {
        let merge_commit = merged.merge_commit;
        ensure_present(repo, merged).await?;
        let parents = parents(repo, merge_commit).await?;
        if let [_, merged_in @ ..] = parents.as_slice()
            && !merged_in.is_empty()
        {
            ensure!(
                merges_head(repo, merged_in, merged.head).await?,
                "{merge_commit} merges commits other than the PR's head, so Shoal cannot tell which changes are the PR's; revert it by hand"
            );
            return Ok(Self::Commit(merge_commit.clone()));
        }
        if let Some(rebased) = rebased(repo, merged).await? {
            return Ok(Self::Commits(rebased));
        }
        ensure!(
            squashed(repo, merged, &parents).await?,
            "Shoal cannot tell which commits on the base branch merged the PR; revert it by hand"
        );
        Ok(Self::Commits(vec![merge_commit.clone()]))
    }

    /// The `git revert` command that applies the merge's inverse to the
    /// worktree without committing it.
    fn revert_command(&self) -> Vec<OsString> {
        let mut args = vec![
            crate::PROGRAM,
            "revert",
            "--no-commit",
            "--no-rerere-autoupdate",
        ];
        match self {
            Self::Commit(commit) => args.extend(["-m", "1", commit.as_str()]),
            Self::Commits(commits) => args.extend(commits.iter().map(CommitId::as_str)),
        }
        args.into_iter().map(OsString::from).collect()
    }
}

/// What reverting a merge left in the worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reverted {
    Committed,
    /// Stopped with these paths in conflict, the revert abandoned.
    Conflicts(Vec<String>),
}

/// What a revert's Git commands take from the workspace, as a publish's
/// commands do, such as the identity the commit records.
#[derive(Debug, Default)]
pub struct Publishing {
    /// The workspace's configured `[env]`.
    pub environment: BTreeMap<String, OsString>,
    /// The settings of its `agent.git_profile`.
    pub profile: Vec<(String, String)>,
}

/// Revert `merge` in the worktree at `repo` and commit the result with
/// `message`, abandoning a revert that conflicts. Each Git command runs as
/// `publishing` says. Changes to tracked files, such as a setup's, would join
/// the revert, so they refuse it, as does a revert that changes nothing.
pub async fn revert(
    repo: &Path,
    merge: &Merge,
    message: &str,
    publishing: &Publishing,
) -> Result<Reverted> {
    let run = |command| run_in(repo, publishing, command);
    ensure!(
        !has_tracked_changes(repo).await?,
        "the worktree has changes to tracked files, which the revert would include"
    );
    let reverted = run(merge.revert_command()).await?;
    if !reverted.succeeded {
        let conflicts = conflicted_paths(repo).await?;
        ensure!(
            !conflicts.is_empty(),
            "git revert failed{}",
            reverted.printed()
        );
        run(abort_command())
            .await?
            .ensure_succeeded("git revert --abort")?;
        return Ok(Reverted::Conflicts(conflicts));
    }
    ensure!(
        has_staged_changes(repo).await?,
        "the base branch no longer has the merge's changes, so there is nothing to revert"
    );
    run(commit_command(message))
        .await?
        .ensure_succeeded("git commit")?;
    Ok(Reverted::Committed)
}

/// How a Git command that changes the worktree ended.
struct Ran {
    succeeded: bool,
    stderr: Vec<u8>,
}

impl Ran {
    /// Refuse a failed run of `what`, with what Git printed, such as why it
    /// could not sign or name the commit.
    fn ensure_succeeded(&self, what: &str) -> Result<()> {
        ensure!(self.succeeded, "{what} failed{}", self.printed());
        Ok(())
    }

    /// What Git printed to stderr, bounded, saying so when it printed
    /// nothing.
    fn printed(&self) -> String {
        match crate::subprocess::diagnostic(&self.stderr).trim() {
            "" => " and printed nothing to stderr".to_owned(),
            diagnostic => format!(": {diagnostic}"),
        }
    }
}

/// How `command`, a Git command that changes the worktree at `repo` as
/// `publishing` says, ended; a conflict may explain its failure. It runs
/// without hooks: one that calls Shoal would wait on the reservation the
/// revert holds.
async fn run_in(repo: &Path, publishing: &Publishing, command: Vec<OsString>) -> Result<Ran> {
    let mut git = crate::isolated_command(repo);
    crate::env::apply_configured(&mut git, &publishing.environment);
    for (key, value) in &publishing.profile {
        git.arg("-c").arg(format!("{key}={value}"));
    }
    // Git takes the last `-c` for a key, so a profile's `core.hooksPath`
    // would undo the isolated command's.
    git.args(["-c", "core.hooksPath=/dev/null"]);
    // Each command begins with Git's program, which `command` names.
    git.args(command.iter().skip(1));
    let output = crate::bounded(git).capture().await?;
    Ok(Ran {
        succeeded: output.status.success(),
        stderr: output.stderr,
    })
}

fn commit_command(message: &str) -> Vec<OsString> {
    [crate::PROGRAM, "commit", "--no-edit", "-m", message]
        .into_iter()
        .map(OsString::from)
        .collect()
}

fn abort_command() -> Vec<OsString> {
    [crate::PROGRAM, "revert", "--abort"]
        .into_iter()
        .map(OsString::from)
        .collect()
}

async fn has_tracked_changes(repo: &Path) -> Result<bool> {
    let status = crate::run(repo, &["status", "--porcelain", "--untracked-files=no"]).await?;
    Ok(!status.trim().is_empty())
}

async fn has_staged_changes(repo: &Path) -> Result<bool> {
    let staged = crate::run(repo, &["diff", "--cached", "--name-only"]).await?;
    Ok(!staged.trim().is_empty())
}

/// The paths the worktree's index has in conflict.
async fn conflicted_paths(repo: &Path) -> Result<Vec<String>> {
    let paths = crate::run(repo, &["diff", "--name-only", "--diff-filter=U", "-z"]).await?;
    Ok(paths
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
}

/// The parents of `commit`, first parent first.
async fn parents(repo: &Path, commit: &CommitId) -> Result<Vec<CommitId>> {
    let line = crate::run(repo, &["rev-list", "--parents", "-n", "1", commit.as_str()])
        .await
        .with_context(|| format!("the merge commit {commit} is not in the repository"))?;
    // The commit itself comes first.
    Ok(line
        .split_whitespace()
        .skip(1)
        .map(CommitId::from)
        .collect())
}

/// Whether one of `merged_in`, a merge commit's later parents, has the PR
/// head's tree: the head itself, or the commit a forge squashed it into.
async fn merges_head(repo: &Path, merged_in: &[CommitId], head: &CommitId) -> Result<bool> {
    let head_tree = tree(repo, head).await?;
    for parent in merged_in {
        if tree(repo, parent).await? == head_tree {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The base's latest first-parent commits up to the merge commit, newest
/// first, when they are copies of the PR's several commits.
async fn rebased(repo: &Path, merged: &Merged<'_>) -> Result<Option<Vec<CommitId>>> {
    if merged.commits.len() < 2 {
        return Ok(None);
    }
    let latest = first_parent_commits(repo, merged.merge_commit, merged.commits.len()).await?;
    let copies = patch_ids(repo, &latest).await? == patch_ids(repo, merged.commits).await?;
    Ok(copies.then_some(latest))
}

/// Whether the single-parent merge commit holds exactly the PR's changes:
/// its tree is the PR's head merged onto its parent, and it is not one of
/// several PR commits a rebase copied, whose revert would leave the others.
async fn squashed(repo: &Path, merged: &Merged<'_>, parents: &[CommitId]) -> Result<bool> {
    let [parent] = parents else {
        return Ok(false);
    };
    let merge_commit = merged.merge_commit;
    let merged_onto_parent =
        crate::merge_tree::merged_tree(repo, parent.as_str(), merged.head.as_str())
            .await
            .context("merge the PR's head onto the base")?;
    if merged_onto_parent != Some(tree(repo, merge_commit).await?) {
        return Ok(false);
    }
    if merged.commits.len() < 2 {
        return Ok(true);
    }
    let own = patch_ids(repo, std::slice::from_ref(merge_commit)).await?;
    let copied = patch_ids(repo, merged.commits).await?;
    Ok(!own.iter().any(|id| copied.contains(id)))
}

async fn tree(repo: &Path, commit: &CommitId) -> Result<String> {
    let tree = crate::run(repo, &["rev-parse", &format!("{commit}^{{tree}}")]).await?;
    Ok(tree.trim().to_owned())
}

/// Fetch the PR's head from `origin` when it or the PR's commits are
/// missing, as once its branch is gone.
async fn ensure_present(repo: &Path, merged: &Merged<'_>) -> Result<()> {
    let needed: Vec<CommitId> = merged
        .commits
        .iter()
        .cloned()
        .chain([merged.head.clone()])
        .collect();
    if has_all(repo, &needed).await? {
        return Ok(());
    }
    let head_ref = merged.head_ref.context(
        "the PR's commits are not in the repository, and the forge keeps no ref for them",
    )?;
    // Without hooks, as the revert's commands run: the daemon holds the
    // workspace's reservation meanwhile.
    crate::fetch::with_temporary_ref(repo, "revert", crate::run_isolated, async |reference| {
        crate::fetch::fetch_commit(repo, "origin", head_ref, reference, crate::run_isolated).await
    })
    .await
    .context("could not fetch the PR's commits")?;
    ensure!(
        has_all(repo, &needed).await?,
        "the PR's head does not have the commits the forge lists for it"
    );
    Ok(())
}

async fn has_all(repo: &Path, commits: &[CommitId]) -> Result<bool> {
    for commit in commits {
        if !crate::has_commit(repo, commit.as_str()).await? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The latest `count` first-parent commits up to `commit`, newest first.
async fn first_parent_commits(
    repo: &Path,
    commit: &CommitId,
    count: usize,
) -> Result<Vec<CommitId>> {
    let count = format!("--max-count={count}");
    let log = crate::run(
        repo,
        &["rev-list", "--first-parent", &count, commit.as_str()],
    )
    .await?;
    Ok(log.lines().map(CommitId::from).collect())
}

/// The stable patch IDs of `commits`' changes, sorted, so copies of the same
/// changes compare equal whatever their order and commit IDs.
async fn patch_ids(repo: &Path, commits: &[CommitId]) -> Result<Vec<String>> {
    let mut show = crate::isolated_command(repo);
    show.args([
        "show",
        "--no-color",
        "--no-ext-diff",
        "--patch",
        "--format=commit %H",
    ])
    .args(commits.iter().map(CommitId::as_str));
    let patches = crate::bounded(show).output().await?;
    let mut patch_id = crate::isolated_command(repo);
    patch_id.args(["patch-id", "--stable"]);
    let ids = crate::bounded(patch_id).input(patches).output().await?;
    Ok(sorted_patch_ids(&ids))
}

/// The patch IDs of `git patch-id` output, sorted.
fn sorted_patch_ids(output: &str) -> Vec<String> {
    let mut ids: Vec<String> = output
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect();
    ids.sort();
    ids
}

#[cfg(test)]
mod tests;
