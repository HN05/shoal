use anyhow::Result;
use shoal_links::merge_warning::{Merged, warning};

use crate::{
    daemon::Manager,
    git::{self, default_branch::DefaultBranchLookup},
    model::MergeWarning,
};
use shoal_protocol::space_names::SpaceSelector;

impl Manager {
    pub async fn branch_merge_warning(
        &self,
        selector: &SpaceSelector,
    ) -> Result<Option<MergeWarning>> {
        let workspace = self.spaces.workspace(selector).await?;
        let recorded = self.spaces.recorded_changed_on_both_sides(&workspace);
        let Some(recorded) = recorded.filter(|recorded| !recorded.files.is_empty()) else {
            return Ok(None);
        };
        let repo = self
            .repositories
            .repository(workspace.repository_id())
            .await?;
        let target = git::default_branch::resolve(&repo.path, DefaultBranchLookup::Cached).await?;
        let head = git::resolve_commit(&workspace.path, "HEAD", git::run_isolated).await?;
        let merged = Merged {
            head,
            target: target.into(),
        };
        let branch = workspace.require_branch("merging")?.to_owned();
        Ok(warning(branch.into(), vec![recorded], &merged))
    }
}

#[cfg(test)]
mod tests;
