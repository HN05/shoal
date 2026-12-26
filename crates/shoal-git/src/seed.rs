//! The seed's worktree is locked so pruning and adoption leave it alone.
use std::{
    collections::HashSet,
    path::{Component, Path},
};

use anyhow::Result;
use shoal_refs::{BranchName, CommitId};

use super::{run, run_isolated, run_without_submodules};

pub async fn branch_commit(repo: &Path, branch: &BranchName) -> Result<CommitId> {
    super::resolve_commit(repo, &super::local_ref(branch), run).await
}

pub async fn add_worktree(repo: &Path, path: &Path, commit: &str, reason: &str) -> Result<()> {
    super::worktree_add::run(|| {
        let mut command = super::isolated_command_without_submodules(repo);
        command
            .args([
                "worktree", "add", "--detach", "--lock", "--reason", reason, "--",
            ])
            .arg(path)
            .arg(commit);
        command
    })
    .await
    .map(drop)
}

/// Move the seed to `commit`, discarding tracked edits a build made. Git
/// rewrites only the files that differ, so the others keep their times and
/// the next seed build stays incremental.
pub async fn check_out(worktree: &Path, commit: &str) -> Result<()> {
    run_without_submodules(worktree, &["checkout", "--detach", "--force", commit, "--"])
        .await
        .map(drop)
}

pub async fn remove_worktree(repo: &Path, path: &Path) -> Result<()> {
    let path = path.to_string_lossy();
    run_isolated(
        repo,
        &["worktree", "remove", "--force", "--force", "--", &path],
    )
    .await
    .map(drop)
}

pub async fn head(worktree: &Path) -> Result<CommitId> {
    super::queries::head(worktree).await?.commit()
}

pub async fn changed_between(repo: &Path, from: &str, to: &str) -> Result<HashSet<String>> {
    let listing = run(
        repo,
        &["diff", "--name-only", "-z", "--no-renames", from, to],
    )
    .await?;
    Ok(names(&listing).collect())
}

#[derive(Debug)]
pub enum Changes {
    Paths(HashSet<String>),
    Indirect(String),
}

/// The worktree's files that Git neither tracks nor ignores, as they were when
/// listed.
#[derive(Debug)]
pub struct Untracked(Changes);

pub async fn untracked(worktree: &Path) -> Result<Untracked> {
    let listing = run(
        worktree,
        &["ls-files", "-z", "--others", "--exclude-standard"],
    )
    .await?;
    let root = worktree.to_owned();
    crate::fsutil::off_runtime::run(move || untracked_inputs(&root, &listing)).await
}

/// Whether the worktree has any file that Git does not track, ignored or not.
pub async fn holds_untracked(worktree: &Path) -> Result<bool> {
    let args = [
        "ls-files",
        "-z",
        "--others",
        "--directory",
        "--no-empty-directory",
    ];
    Ok(names(&run(worktree, &args).await?).next().is_some())
}

pub async fn changed_since(worktree: &Path, commit: &str) -> Result<Changes> {
    let untracked = untracked(worktree).await?;
    changed_since_listing(worktree, commit, &untracked).await
}

/// As [`changed_since`], with the untracked files of an earlier listing, so
/// files that arrived since, such as outputs, do not count.
pub async fn changed_since_listing(
    worktree: &Path,
    commit: &str,
    untracked: &Untracked,
) -> Result<Changes> {
    let diff = run(
        worktree,
        &[
            "diff",
            "--raw",
            "-z",
            "--no-renames",
            "--ignore-submodules=none",
            commit,
            "--",
        ],
    )
    .await?;
    let mut paths = match tracked_changes(&diff)? {
        Changes::Paths(paths) => paths,
        indirect @ Changes::Indirect(_) => return Ok(indirect),
    };
    match &untracked.0 {
        Changes::Paths(extra) => paths.extend(extra.iter().cloned()),
        Changes::Indirect(path) => return Ok(Changes::Indirect(path.clone())),
    }
    Ok(Changes::Paths(paths))
}

fn tracked_changes(diff: &str) -> Result<Changes> {
    let mut paths = HashSet::new();
    let mut records = names(diff);
    while let Some(header) = records.next() {
        let path = records
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing path in Git diff"))?;
        if header
            .trim_start_matches(':')
            .split_whitespace()
            .take(2)
            .any(|mode| matches!(mode, "120000" | "160000"))
        {
            return Ok(Changes::Indirect(path));
        }
        paths.insert(path);
    }
    Ok(Changes::Paths(paths))
}

fn untracked_inputs(root: &Path, listing: &str) -> Result<Untracked> {
    let mut paths = HashSet::new();
    for path in names(listing) {
        let metadata = root.join(&path).symlink_metadata()?;
        if metadata.is_dir() || metadata.is_symlink() {
            return Ok(Untracked(Changes::Indirect(path)));
        }
        paths.insert(path);
    }
    Ok(Untracked(Changes::Paths(paths)))
}

/// A worktree's tracked files, split by whether their content matches HEAD.
#[derive(Default)]
pub struct TrackedFiles {
    pub unmodified: Vec<String>,
    pub modified: Vec<String>,
}

pub async fn tracked_files(worktree: &Path) -> Result<TrackedFiles> {
    let tracked = run(worktree, &["ls-files", "-z"]).await?;
    let modified = run(
        worktree,
        &["diff", "--name-only", "-z", "--no-renames", "HEAD"],
    )
    .await?;
    let modified: HashSet<String> = names(&modified).collect();
    let (modified, unmodified) = names(&tracked).partition(|name| modified.contains(name));
    Ok(TrackedFiles {
        unmodified,
        modified,
    })
}

/// The `outputs` of the worktree that hold no tracked file, its checked-out
/// submodules' included, so deleting them leaves the worktree as clean as
/// it was.
pub async fn untracked_outputs(worktree: &Path, outputs: &[String]) -> Result<Vec<String>> {
    if outputs.is_empty() {
        return Ok(Vec::new());
    }
    let pathspecs: Vec<String> = outputs
        .iter()
        .map(|output| format!(":(literal){output}"))
        .collect();
    let mut args = vec!["ls-files", "-z", "--recurse-submodules", "--"];
    args.extend(pathspecs.iter().map(String::as_str));
    let listing = super::run_isolated(worktree, &args).await?;
    let tracked: Vec<String> = names(&listing).collect();
    Ok(outputs
        .iter()
        .filter(|output| !tracked.iter().any(|file| holds(output, file)))
        .cloned()
        .collect())
}

fn holds(output: &str, file: &str) -> bool {
    let output: Vec<_> = Path::new(output)
        .components()
        .filter(|component| *component != Component::CurDir)
        .collect();
    !output.is_empty() && Path::new(file).components().take(output.len()).eq(output)
}

fn names(listing: &str) -> impl Iterator<Item = String> + '_ {
    listing
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests;
