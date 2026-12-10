//! A branch's series of commits, which `[review] unit = "commit"` reviews
//! commit by commit, as `docs/design/reviews.md` describes.
use std::path::Path;

use anyhow::Result;
use shoal_refs::CommitId;

use crate::{config::repo::ReviewUnit, git, git::series::SeriesCommit};

/// The commits from `base` to `head`, oldest first, in the repository of
/// `worktree`, when `unit` reviews them one by one; none when it reviews
/// the change as a whole, as it does a series of one commit or one that
/// holds a merge.
pub(crate) async fn by_commit(
    worktree: &Path,
    (base, head): (&CommitId, &CommitId),
    unit: ReviewUnit,
) -> Result<Option<Vec<SeriesCommit>>> {
    if unit == ReviewUnit::Pr {
        return Ok(None);
    }
    let commits = git::series::commits(worktree, base, head).await?;
    Ok(commits.filter(|commits| commits.len() > 1))
}
