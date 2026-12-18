use std::path::Path;

use anyhow::{Result, ensure};
use shoal_refs::{BranchName, CommitId};

use super::unsaved;
use crate::{run_isolated, temporary_index::TemporaryIndex};

pub enum Files {
    All,
    Archivable { max_bytes: Option<u64> },
}

enum Contents {
    Clean,
    Changed,
    Omitted,
}

pub struct Snapshot {
    pub files_omitted: bool,
    pub branch: Option<BranchName>,
    pub head: CommitId,
    pub commit: CommitId,
}

/// A temporary index keeps the worktree's own index and files untouched. A
/// branch switch or commit while it is taken fails it, so its HEAD always
/// matches its files.
pub async fn snapshot(worktree: &Path, message: &str, files: Files) -> Result<Snapshot> {
    let (branch, head) = head_state(worktree).await?;
    // A checkpoint's ref would name HEAD, and a ref to a missing object
    // breaks every fetch in the repository.
    ensure!(
        crate::predicates::has_commit(worktree, head.as_str()).await?,
        "HEAD names commit {head}, which the repository lacks, so no checkpoint can keep it"
    );
    let (commit, files_omitted) = match files.inspect(worktree).await? {
        Contents::Changed => snapshot_commit(worktree, &head, message).await?,
        Contents::Clean => (head.clone(), false),
        Contents::Omitted => (head.clone(), true),
    };
    ensure!(
        head_state(worktree).await? == (branch.clone(), head.clone()),
        "HEAD moved while the checkpoint was taken; take it again"
    );
    Ok(Snapshot {
        files_omitted,
        branch,
        head,
        commit,
    })
}

pub async fn files_state(worktree: &Path) -> Result<(CommitId, String)> {
    let (_, head) = head_state(worktree).await?;
    let tree = TemporaryIndex::copy_of(worktree).await?.tree().await?;
    Ok((head, tree))
}

async fn head_state(worktree: &Path) -> Result<(Option<BranchName>, CommitId)> {
    let head = crate::queries::head(worktree).await?;
    Ok((head.branch(), head.commit()?))
}

impl Files {
    async fn inspect(self, worktree: &Path) -> Result<Contents> {
        match self {
            Self::All => all_files(worktree).await,
            Self::Archivable { max_bytes } => archivable_files(worktree, max_bytes).await,
        }
    }
}

async fn all_files(worktree: &Path) -> Result<Contents> {
    let status = run_isolated(
        worktree,
        &["status", "--porcelain", "--untracked-files=all"],
    )
    .await?;
    Ok(if status.is_empty() {
        Contents::Clean
    } else {
        Contents::Changed
    })
}

async fn archivable_files(worktree: &Path, max_bytes: Option<u64>) -> Result<Contents> {
    let Some(files) = unsaved::read_status(worktree).await? else {
        return Ok(Contents::Omitted);
    };
    if files.is_empty() && files.large_files.is_empty() {
        return Ok(Contents::Clean);
    }
    if let Some(limit) = max_bytes
        && files.bytes(worktree).await? > limit
    {
        return Ok(Contents::Omitted);
    }
    Ok(Contents::Changed)
}

/// HEAD itself when the files that changed are all
/// [left out](crate::left_out). The snapshot omits files when it leaves out
/// a large file, which unlike build output is no one's to rebuild.
async fn snapshot_commit(
    worktree: &Path,
    head: &CommitId,
    message: &str,
) -> Result<(CommitId, bool)> {
    let index = TemporaryIndex::copy_of(worktree).await?;
    let (tree, left_out) = index.tree_leaving_out().await?;
    let files_omitted = !left_out.large_files.is_empty();
    let head_tree = crate::revision(worktree, &format!("{head}^{{tree}}"), run_isolated).await?;
    if tree == head_tree.trim() {
        return Ok((head.clone(), files_omitted));
    }
    let commit = index
        .run(&["commit-tree", &tree, "-p", head.as_str(), "-m", message])
        .await?;
    Ok((commit.trim().into(), files_omitted))
}
