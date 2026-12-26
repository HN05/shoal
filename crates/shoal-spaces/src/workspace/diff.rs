mod streaming;

use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context, Result, bail, ensure};

use crate::{
    git,
    model::{Base, Checkout, DiffBase, DiffRun, Workspace},
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::CommitId;

impl Spaces {
    pub async fn worktree_patch(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<String> {
        let base = self.diff_base(daemon, selector).await?;
        git::diff::patch(&base.path, base.commit.as_str()).await
    }

    pub async fn diff_base(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<DiffBase> {
        let workspace = self.workspace(selector).await?;
        // Git reads the recorded path only while the workspace's own
        // worktree is there, not a checkout that replaced it.
        self.verify_worktree(daemon, &workspace).await?;
        let Checkout::Created { base, .. } = &workspace.checkout else {
            bail!(
                "workspace {} has no worktree yet; its preparation creates it",
                workspace.name
            );
        };
        let commit = self.work_start(&workspace, base).await?;
        ensure!(
            !commit.as_str().is_empty() && !commit.as_str().contains('\n'),
            "Git returned an ambiguous fork point"
        );
        Ok(DiffBase {
            workspace_id: workspace.id,
            commit,
            path: workspace.repository.worktree.path,
            machine: None,
            // Running nothing as the workspace's, until the request that
            // asks for it says how its caller runs the diff.
            run: DiffRun::Read,
        })
    }

    /// Where the workspace's own work starts: where it left its base
    /// branch, or past a merged base's work that HEAD still holds.
    async fn work_start(&self, workspace: &Workspace, base: &Base) -> Result<CommitId> {
        let start = if let Some(reference) = base.reference.as_deref() {
            git::diff::branch_start(&workspace.path, reference)
                .await
                .context("cannot determine the fork point; the base branch may have been deleted or have unrelated history")?
        } else {
            git::diff::merge_base(&workspace.path, base.commit.as_str()).await?
        };
        let merged = shoal_store::spaces::workspace_row(&self.store.state(), &workspace.id)
            .and_then(|row| row.base()?.merged_head.clone());
        match merged {
            Some(merged) => git::diff::past_merged(&workspace.path, start, &merged).await,
            None => Ok(start),
        }
    }
}
