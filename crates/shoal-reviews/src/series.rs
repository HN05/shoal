//! A branch's series of commits, which `[review] unit = "commit"` reviews
//! commit by commit, as `docs/design/reviews.md` describes.
use std::path::Path;

use anyhow::Result;
use shoal_refs::CommitId;

use crate::{config::repo::ReviewUnit, git, git::series::SeriesCommit};

/// The commits from `base` to `head`, oldest first, in the repository of
/// `worktree`, when `unit` attests them one by one; none when it attests
/// the change as a whole, as it does a series that holds a merge or has no
/// commits. A series of one commit is attested commit by commit too, so a
/// series that shrank to one keeps its commit's review; its own requests
/// review it as a whole, which counts for that commit.
pub(crate) async fn by_commit(
    worktree: &Path,
    (base, head): (&CommitId, &CommitId),
    unit: ReviewUnit,
) -> Result<Option<Vec<SeriesCommit>>> {
    if unit == ReviewUnit::Pr {
        return Ok(None);
    }
    let commits = git::series::commits(worktree, base, head).await?;
    Ok(commits.filter(|commits| !commits.is_empty()))
}

/// Whether a request reviews `series` commit by commit: a series of one
/// commit is the same as its whole change, which the request reviews.
pub(crate) fn splits(series: &[SeriesCommit]) -> bool {
    series.len() > 1
}
