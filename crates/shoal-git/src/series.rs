use std::path::Path;

use anyhow::Result;
use shoal_refs::CommitId;

/// The patch ID of each commit of `base..head` in `repo`, oldest first;
/// none when the series holds a merge, whose changes no patch ID states.
/// A whitespace or binary change changes a commit's ID. Two series whose
/// IDs are equal make the same changes, commit by commit, whatever their
/// bases and commit IDs.
pub async fn patch_ids(
    repo: &Path,
    base: &CommitId,
    head: &CommitId,
) -> Result<Option<Vec<String>>> {
    let range = format!("{base}..{head}");
    let merges = crate::run(repo, &["rev-list", "--merges", "--count", &range]).await?;
    if merges.trim() != "0" {
        return Ok(None);
    }
    let mut log = crate::isolated_command(repo);
    log.args([
        "log",
        "--reverse",
        "--no-color",
        "--no-ext-diff",
        "--binary",
        "--patch",
        "--format=commit %H",
        &range,
    ]);
    let patches = crate::bounded(log).output().await?;
    let mut patch_id = crate::isolated_command(repo);
    patch_id.args(["patch-id", "--verbatim"]);
    let ids = crate::bounded(patch_id).input(patches).output().await?;
    Ok(Some(
        (ids.lines())
            .filter_map(|line| line.split_whitespace().next())
            .map(str::to_owned)
            .collect(),
    ))
}

#[cfg(test)]
mod tests;
