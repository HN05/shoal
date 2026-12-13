use std::path::Path;

use anyhow::Result;
use shoal_refs::CommitId;

use crate::{config::repo::ReviewUnit, git, git::series::SeriesCommit};

/// A series of one commit is attested commit by commit too, so a series that
/// shrank to one keeps its commit's review. Its own requests review it as a
/// whole, which counts for that commit.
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

/// A series of one commit is the same as its whole change.
pub(crate) fn splits(series: &[SeriesCommit]) -> bool {
    series.len() > 1
}
