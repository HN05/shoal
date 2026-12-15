use anyhow::{Result, bail, ensure};
use shoal_store::workspace_records::StoredBase;

use super::{Copied, CopyPlace, FilesCheck, Source};
use crate::{
    Spaces,
    daemon::Daemon,
    model::{Base, Repository, Workspace},
    protocol::CopySource,
    state::WorkspaceState,
    workspace::NewWorkspace,
};

impl Spaces {
    /// The live workspace that `request` copies, while its worktree is
    /// still to be created, which only a copy that reads its files once its
    /// own worktree is created takes.
    pub(super) async fn unborn_source(
        &self,
        request: &CopySource,
        check: FilesCheck,
    ) -> Result<Option<Workspace>> {
        if check != FilesCheck::AtCreation || request.checkpoint.is_some() {
            return Ok(None);
        }
        let Ok(workspace) = self.workspace(&request.workspace).await else {
            return Ok(None);
        };
        let unborn =
            workspace.state == WorkspaceState::Preparing && workspace.checkout.is_pending();
        Ok(unborn.then_some(workspace))
    }

    /// Records a copy of `source`, whose worktree is still to be created,
    /// on a new branch: its HEAD and base are unknown until then.
    pub(super) async fn record_unborn_copy(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        source: &Workspace,
        place: CopyPlace,
        new: &NewWorkspace<'_>,
    ) -> Result<super::super::creation::RecordedWorkspace> {
        ensure!(
            source.repository_id() == &repo.id,
            "workspace {} belongs to another repository",
            source.name
        );
        let requested = match place {
            CopyPlace::Branch(Some(branch)) => branch,
            CopyPlace::Branch(None) => match source.branch() {
                Some(branch) => format!("{branch}-copy"),
                None => bail!(
                    "workspace {} has no worktree yet; name the copy's branch",
                    source.name
                ),
            },
            CopyPlace::Commit => bail!(
                "workspace {} has no worktree yet, so no commit to copy it at",
                source.name
            ),
        };
        let copied = Copied {
            source: source.id.clone(),
            checkpoint: None,
            base: None,
            base_branch: None,
        };
        (self.insert_copy(daemon, repo, (requested, None), copied, new)).await
    }

    /// Records the base of the copy `workspace`, which its source had yet
    /// to read as the copy was recorded: the source's base, or else its
    /// HEAD, and the workspace its source builds on.
    pub(super) async fn record_unborn_copy_base(
        &self,
        workspace: &Workspace,
        source: &Source,
    ) -> Result<()> {
        // Stack first: a retry takes a recorded base as one that stacked.
        if let Some(branch) = &source.base_branch {
            let repository = workspace.repository_id();
            (self.stack_on_branch_owner(repository, &workspace.id, branch)).await?;
        }
        let base = (source.base.clone()).unwrap_or_else(|| Base {
            commit: source.head.clone(),
            reference: None,
        });
        let (id, worktree) = (
            workspace.id.clone(),
            workspace.repository.worktree.id.clone(),
        );
        (self.store)
            .write(move |db| {
                let base = StoredBase {
                    commit: base.commit,
                    reference: base.reference,
                };
                super::super::creation::write_base(db, (&id, &worktree), base)
            })
            .await
    }
}
