use std::path::Path;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use super::decide::Facts;
use super::operation::Merging;
use super::record::{MergeRecord, MergeState, PlannedMerge};
use crate::{Spaces, git, log, model::MergedBranch};

impl Spaces {
    /// [`Self::merge_facts`], or nothing known where the repository cannot
    /// be read, so that the step runs again or fails as reported.
    pub(super) async fn merge_facts_or_unknown(&self, merging: &Merging) -> Facts {
        self.merge_facts(merging).await.unwrap_or_else(|error| {
            log!(
                "merge {} not checked against its repository: {error:#}",
                merging.id
            );
            Facts::default()
        })
    }

    /// What the repository of the workspace `merging` merges shows of the
    /// step it stands at: whether the default branch holds the planned
    /// merge, or whether the branch it pushes to holds the merged commit.
    pub(super) async fn merge_facts(&self, merging: &Merging) -> Result<Facts> {
        let workspace = self.workspace_by_id(&merging.workspace).await?;
        let (path, record) = (workspace.path.as_path(), &merging.record);
        Ok(match merging.state {
            MergeState::Merging => Facts {
                landed: landed((&workspace.id, path), record.planned.as_ref()).await?,
                published: false,
            },
            MergeState::Pushing => Facts {
                landed: None,
                published: published(path, record).await?,
            },
        })
    }
}

/// The merge the default branch holds, once its tip holds the planned
/// source commit by any method.
async fn landed(
    (workspace, path): (&SpaceId, &Path),
    planned: Option<&PlannedMerge>,
) -> Result<Option<MergedBranch>> {
    let Some(planned) = planned else {
        return Ok(None);
    };
    let default = &planned.default_refresh.branch;
    let Some(tip) = git::status::local_branch_commit(path, default).await? else {
        return Ok(None);
    };
    let holds = git::status::merged_into(path, planned.source.as_str(), tip.as_str()).await?;
    Ok(holds.then(|| planned.landed_at(workspace, tip)))
}

async fn published(path: &Path, record: &MergeRecord) -> Result<bool> {
    let (Some(merged), Some(push)) = (&record.merged, record.push()) else {
        return Ok(false);
    };
    git::merge::published(path, push, &merged.commit).await
}
