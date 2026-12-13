//! A Git source's change is written in an edit worktree of its clone, then
//! committed and pushed, while the clone stays as the remote has it.
use std::path::Path;

use anyhow::{Result, bail};
use shoal_git::source_clone::{self, Pushed};
use shoal_refs::CommitId;

use super::{Files, write::change_folder};

pub(crate) struct Commit<'a> {
    pub(crate) base: &'a CommitId,
    pub(crate) relative: &'a str,
    pub(crate) held: Option<&'a Files>,
    pub(crate) files: Option<&'a Files>,
    pub(crate) message: &'a str,
}

/// The worktree goes either way, so a failure leaves the source as the
/// remote has it.
pub(crate) async fn push(
    clone: &Path,
    worktree: &Path,
    commit: Commit<'_>,
) -> Result<Option<CommitId>> {
    source_clone::add_edit_worktree(clone, worktree, commit.base).await?;
    let pushed = commit_and_push(clone, worktree, commit).await;
    let removed = shoal_git::detached::remove(worktree).await;
    let pushed = pushed?;
    removed?;
    Ok(pushed)
}

async fn commit_and_push(
    clone: &Path,
    worktree: &Path,
    commit: Commit<'_>,
) -> Result<Option<CommitId>> {
    let folder = worktree.join(commit.relative);
    let (held, files) = (commit.held.cloned(), commit.files.cloned());
    let changed = move || change_folder(&folder, held.as_ref(), files.as_ref());
    tokio::task::spawn_blocking(changed).await??;
    if !source_clone::commit_path(worktree, commit.relative, commit.message).await? {
        return Ok(None);
    }
    let branch = source_clone::followed_branch(clone).await?;
    if let Pushed::Done(pushed) = source_clone::push(worktree, &branch).await? {
        return Ok(Some(pushed));
    }
    let onto = source_clone::fetch_followed(worktree, &branch).await?;
    source_clone::rebase_unless_changed(worktree, &onto, commit.base, commit.relative).await?;
    match source_clone::push(worktree, &branch).await? {
        Pushed::Done(pushed) => Ok(Some(pushed)),
        Pushed::Rejected => {
            bail!("{branch} moved on again while Shoal rebased onto it; run the command again")
        }
    }
}
