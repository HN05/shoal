//! Following the default branch's CI runs for the commit a merge pushed,
//! through the lookup that follows a merged PR's.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::daemon::PushedMerge;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use std::path::Path;

use crate::{
    git, log,
    model::{MergePush, MergedBranch},
};

impl Spaces {
    /// Follow the CI runs of `merged`, a merge of the workspace `workspace`
    /// whose push to `push` published it from the repository at `path`. A
    /// failure only logs, so the merge's outcome stands.
    pub async fn follow_pushed_merge_runs(
        &self,
        daemon: &dyn Daemon,
        (workspace, path): (&SpaceId, &Path),
        push: &MergePush,
        merged: &MergedBranch,
    ) {
        let followed = async {
            let pushed = pushed_merge((workspace, path), push, merged).await?;
            daemon.merges().follow_pushed_merge(pushed).await
        };
        if let Err(error) = followed.await {
            log!("CI runs of the pushed merge not followed: {error:#}");
        }
    }
}

pub async fn pushed_merge(
    (workspace, path): (&SpaceId, &Path),
    push: &MergePush,
    merged: &MergedBranch,
) -> Result<PushedMerge> {
    Ok(PushedMerge {
        space: workspace.clone(),
        remotes: git::remote_push_urls(path, &push.remote).await?,
        branch: push.branch().into(),
        commit: merged.commit.clone(),
    })
}
