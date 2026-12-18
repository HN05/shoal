//! A restored workspace's worktree, opened again on its branch at the
//! removed HEAD with the unsaved files its removal checkpoint keeps.
use crate::Spaces;
use crate::daemon::Daemon;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::BranchName;

use anyhow::{Result, bail, ensure};

use super::super::workspace::commits::{NewPlace, NewRecord};
use super::super::workspace::creation::WorkspaceSource;
use crate::{
    git,
    model::{
        Checkpoint, Head, KeptPreparation, OpenedWorkspace, PreparedBranch, RemovedSpace,
        Repository,
    },
};

impl Spaces {
    /// At the removed HEAD on its branch, or at that commit for a workspace
    /// without a branch, with its unsaved files. Warns when another branch
    /// has to take it. A workspace whose worktree fails is reopened too,
    /// failed, with the failure among `warnings`, so the restore goes on and
    /// its preparation retries the worktree.
    pub(super) async fn reopen_worktree(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        parent: SpaceId,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        let new = NewRecord {
            id: Some(removed.space_id.clone()),
            worktree: Some(removed.kept_worktree()?.checkpoint.worktree_id.clone()),
            place: NewPlace::Below(parent),
        };
        let kept = Kept::of(removed, removed.kept_worktree()?)?;
        let opened = self.reopen_kept(daemon, kept, new, warnings).await;
        let opened = match opened {
            Ok(opened) => opened,
            Err(error) => (self.failed_reopening(removed, error, warnings)).await?,
        };
        // Also for one whose worktree failed: the restore ends the record.
        let builds_on = removed.kept_worktree()?.builds_on;
        let worktree = &opened.workspace.repository.worktree.id;
        self.record_builds_on(worktree, builds_on).await?;
        self.record_kept_mode(removed).await
    }

    /// A new worktree from `preparation`, the inputs of the preparation a
    /// package of `removed` carried, as a new start of the workspace makes
    /// it. A worktree that fails is reopened failed, as
    /// [`Self::reopen_worktree`] says.
    pub(super) async fn reopen_preparing(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        preparation: &KeptPreparation,
        parent: SpaceId,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        let new = super::super::workspace::NewWorkspace {
            options: crate::protocol::CreationOptions {
                name: Some(removed.name.clone()),
                skip_setup: preparation.setup_skipped,
                disposable: removed.disposable,
                ..Default::default()
            },
            id: Some(removed.space_id.clone()),
            worktree: Some(preparation.worktree_id.clone()),
            parent,
            ..Default::default()
        };
        let repository = removed.repository()?;
        if let Err(error) = self
            .prepare_carried(daemon, repository, preparation, new)
            .await
        {
            self.failed_reopening(removed, error, warnings).await?;
        }
        self.record_kept_mode(removed).await
    }

    /// The workspace `new` on the branch of `preparation`, which a remote
    /// has, or which its worktree's creation makes from its base.
    async fn prepare_carried(
        &self,
        daemon: &dyn Daemon,
        repository: &shoal_ids::repository_ids::RepositoryId,
        preparation: &KeptPreparation,
        new: super::super::workspace::NewWorkspace<'static>,
    ) -> Result<()> {
        let (branch, base) = (&preparation.branch, preparation.base.clone());
        match preparation.from {
            PreparedBranch::Remote => {
                let opened =
                    (self.open_branch_with(daemon, repository, branch.as_str(), base, new)).await?;
                ensure!(
                    !opened.reused,
                    "workspace {} has branch {branch} already",
                    opened.workspace.name
                );
            }
            PreparedBranch::New => {
                let (repo, git) = daemon
                    .repositories()
                    .lock_repository(crate::repository::Selector::from(repository))
                    .await?;
                let source = WorkspaceSource::New { base };
                let name = branch.to_string();
                (self.create_branch_workspace(
                    daemon,
                    &repo,
                    name,
                    branch.clone(),
                    source,
                    new,
                    git,
                ))
                .await?;
            }
        }
        Ok(())
    }

    /// The worktree `kept` keeps, at its branch or its commit, as `new`
    /// records it.
    pub(crate) async fn reopen_kept(
        &self,
        daemon: &dyn Daemon,
        kept: Kept<'_>,
        new: NewRecord,
        warnings: &mut Vec<String>,
    ) -> Result<OpenedWorkspace> {
        match kept.worktree.head.clone() {
            Head::Commit(at) => {
                (self.restore_commit_workspace(daemon, kept, new, at).await).map(|workspace| {
                    OpenedWorkspace {
                        workspace,
                        reused: false,
                    }
                })
            }
            Head::Branch(branch) => {
                (self.restore_branch_workspace(daemon, kept, branch, new, warnings)).await
            }
        }
    }

    /// The worktrees whose worker was gone that went with the space as
    /// their last holder, each open again with the space's access and a
    /// hold. Setup does not run there, since no agent works there. A
    /// worktree that fails to open joins `warnings`, so the restore goes on.
    pub(super) async fn reopen_held_worktrees(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        for held in &removed.held_worktrees {
            let worktree = &held.worktree.checkpoint.worktree_id;
            let new = NewRecord {
                id: Some(removed.space_id.clone()),
                worktree: Some(worktree.clone()),
                place: NewPlace::HeldBy(crate::workspace::Holder {
                    space: removed.space_id.clone(),
                    access: held.access,
                    builds_on: held.worktree.builds_on,
                }),
            };
            let kept = Kept::held(removed, &held.worktree);
            match self.reopen_kept(daemon, kept, new, warnings).await {
                Ok(_) => {
                    self.record_builds_on(worktree, held.worktree.builds_on)
                        .await?;
                    self.give_held_access(&removed.space_id, worktree, held.access)
                        .await?;
                }
                Err(error) => {
                    // One recorded before its creation failed waits for a
                    // retry with what it builds on.
                    self.record_builds_on(worktree, held.worktree.builds_on)
                        .await?;
                    warnings.push(format!(
                        "the worktree its removal took, at checkpoint {} of {worktree}, did not open again; its record keeps it: {error:#}",
                        held.worktree.checkpoint.number
                    ));
                }
            }
        }
        Ok(())
    }

    /// Refuses the restore of `removed` while a worktree its record keeps
    /// as held could not open again: its repository must be here, and a
    /// worktree on a branch needs that branch to contain the removed HEAD.
    /// Checked before the space reopens, so a refusal leaves the record,
    /// which owns their checkpoints. A later failure leaves the worktree's
    /// own record, which owns them as well.
    pub(super) async fn check_held_reopenable(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
    ) -> Result<()> {
        for held in &removed.held_worktrees {
            let kept = Kept::held(removed, &held.worktree);
            let repository = crate::repository::Selector::from(kept.repository);
            daemon.repositories().repository(repository).await?;
            if let Head::Branch(branch) = &held.worktree.head {
                let mut warnings = Vec::new();
                (self.restore_branch(daemon, kept, branch.clone(), &mut warnings)).await?;
            }
        }
        Ok(())
    }

    /// The access to `worktree` the space `id` had, with its hold, in the
    /// transaction that forgets the worktree from its removal record.
    async fn give_held_access(
        &self,
        id: &SpaceId,
        worktree: &shoal_ids::worktree_ids::WorktreeId,
        access: crate::model::Access,
    ) -> Result<()> {
        let (id, worktree) = (id.clone(), worktree.clone());
        (self.store)
            .write(move |tx| {
                crate::accesses::records::grant(tx, &id, &worktree, access, true);
                super::records::forget_held(tx, &id, &worktree);
                Ok(())
            })
            .await
    }

    /// The mode and permissions its agents ran with, as its removal kept
    /// them.
    async fn record_kept_mode(&self, removed: &RemovedSpace) -> Result<()> {
        let Some(mode) = removed.mode.clone() else {
            return Ok(());
        };
        let (id, narrowing) = (removed.space_id.clone(), removed.narrowing);
        self.store
            .write(move |tx| crate::spaces::records::record_mode(tx, &id, &mode, &narrowing))
            .await
    }

    /// The failure `error` joins `warnings`. Returns `error` itself when the
    /// restore recorded no workspace.
    async fn failed_reopening(
        &self,
        removed: &RemovedSpace,
        error: anyhow::Error,
        warnings: &mut Vec<String>,
    ) -> Result<OpenedWorkspace> {
        let Some(workspace) = self
            .find_space(&removed.space_id)
            .await?
            .and_then(|space| space.into_workspace().ok())
        else {
            return Err(error);
        };
        if !workspace.checkout.is_pending() {
            return Err(error);
        }
        warnings.push(format!("{error:#}"));
        Ok(OpenedWorkspace {
            workspace,
            reused: false,
        })
    }

    /// Warns when another branch has to take it. A disposable workspace
    /// opens on a branch of its own.
    async fn restore_branch_workspace(
        &self,
        daemon: &dyn Daemon,
        kept: Kept<'_>,
        branch: BranchName,
        new: NewRecord,
        warnings: &mut Vec<String>,
    ) -> Result<OpenedWorkspace> {
        if kept.disposable {
            return (self.restore_on_own_branch(daemon, kept, branch, new, warnings)).await;
        }
        let branch = self.restore_branch(daemon, kept, branch, warnings).await?;
        let base = self.restore_base(daemon, kept).await?;
        let checkpoint = kept.worktree.checkpoint.number;
        let opened = self
            .open_branch_restoring(
                daemon,
                kept.repository,
                branch.as_str(),
                base,
                restored_workspace(kept, new),
                Some(checkpoint),
            )
            .await?;
        // The branch check released the repository gate, so another request
        // may have opened the branch meanwhile; that workspace got no files.
        ensure!(
            !opened.reused,
            "workspace {} opened branch {branch} during the restore",
            opened.workspace.name
        );
        Ok(opened)
    }

    /// On a new branch named after `branch`, which the workspace's record
    /// reserves and its worktree's creation makes at the removed HEAD, as
    /// for a new disposable workspace. Its removal deletes its branch, so it
    /// takes none this machine has, even one at the removed HEAD. A retry
    /// after an interruption takes the branch an earlier try made.
    async fn restore_on_own_branch(
        &self,
        daemon: &dyn Daemon,
        kept: Kept<'_>,
        branch: BranchName,
        new: NewRecord,
        warnings: &mut Vec<String>,
    ) -> Result<OpenedWorkspace> {
        let (repo, git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(kept.repository))
            .await?;
        let own = self.available_branch(&repo, branch.as_str()).await?;
        if own != branch {
            warnings.push(format!(
                "branch {branch} is taken here, so the disposable workspace reopens on branch {own}"
            ));
        }
        let source = WorkspaceSource::Existing {
            branch: crate::git::existing_branch::Branch {
                name: own.clone(),
                remote: None,
            },
            base: self.restore_base(daemon, kept).await?,
            restores: Some(kept.worktree.checkpoint.number),
        };
        let new = restored_workspace(kept, new);
        let workspace =
            (self.create_branch_workspace(daemon, &repo, own.to_string(), own, source, new, git))
                .await?;
        Ok(OpenedWorkspace {
            workspace,
            reused: false,
        })
    }

    /// The fork's PR the restored branch builds on, as its removal kept it.
    async fn record_builds_on(
        &self,
        id: &shoal_ids::worktree_ids::WorktreeId,
        builds_on: Option<crate::forge::numbers::PullNumber>,
    ) -> Result<()> {
        if builds_on.is_none() {
            return Ok(());
        }
        let id = id.to_owned();
        self.store
            .write(move |db| {
                crate::spaces::records::update_worktree(db, &id, |row| row.builds_on = builds_on);
                Ok(())
            })
            .await
    }

    /// The workspace's `branch`, or, when it no longer contains the removed
    /// HEAD, as when the workspace was removed during a rebase, one named
    /// after the short commit, with a warning.
    async fn restore_branch(
        &self,
        daemon: &dyn Daemon,
        kept: Kept<'_>,
        branch: BranchName,
        warnings: &mut Vec<String>,
    ) -> Result<BranchName> {
        let (repo, _guard) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(kept.repository))
            .await?;
        let checkpoint = &kept.worktree.checkpoint;
        if self.ready_branch(&repo, &branch, checkpoint).await? {
            return Ok(branch);
        }
        let short = BranchName::from(checkpoint.head.abbreviated(7));
        ensure!(
            self.ready_branch(&repo, &short, checkpoint).await?,
            "neither branch {branch} nor {short} contains the removed HEAD {}; point one of them back at it to restore the workspace",
            checkpoint.head
        );
        warnings.push(format!(
            "branch {branch} no longer contains the removed HEAD, so the workspace reopens on branch {short}"
        ));
        Ok(short)
    }

    /// At the checkpoint's HEAD, or at a later commit when nothing unsaved
    /// has to be applied. Creates the branch there when it does not exist.
    /// False when it no longer contains HEAD.
    async fn ready_branch(
        &self,
        repo: &Repository,
        branch: &BranchName,
        checkpoint: &Checkpoint,
    ) -> Result<bool> {
        let head = checkpoint.head.as_str();
        if let Some(workspace) = self.list_workspaces().await?.into_iter().find(|workspace| {
            workspace.repository_id() == &repo.id && workspace.branch() == Some(branch)
        }) {
            bail!("workspace {} already uses branch {branch}", workspace.name);
        }
        let local = git::local_ref(branch);
        if !git::ref_exists(&repo.path, &local).await? {
            git::branch::create(&repo.path, branch, head).await?;
            return Ok(true);
        }
        let tip = git::verify_revision(
            &repo.path,
            &format!("{local}^{{commit}}"),
            git::run_isolated,
        )
        .await?;
        let tip = tip.trim();
        if !git::is_ancestor(&repo.path, head, tip, git::isolated_command).await? {
            return Ok(false);
        }
        ensure!(
            tip == checkpoint.head || checkpoint.commit == checkpoint.head,
            "branch {branch} moved past the removed HEAD; open it with shoal new and apply the unsaved files with git cherry-pick --no-commit {}",
            checkpoint.commit
        );
        Ok(true)
    }

    /// So diffs and the stack link come back: its ref while it exists,
    /// otherwise its commit. `None` when neither remains.
    async fn restore_base(&self, daemon: &dyn Daemon, kept: Kept<'_>) -> Result<Option<String>> {
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(kept.repository))
            .await?;
        let Some(base) = &kept.worktree.base else {
            return Ok(None);
        };
        if let Some(reference) = &base.reference
            && git::ref_exists(&repo.path, reference).await?
        {
            return Ok(Some(reference.clone()));
        }
        let commit = &base.commit;
        let exists = git::verify_revision(
            &repo.path,
            &format!("{commit}^{{commit}}"),
            git::run_isolated,
        )
        .await
        .is_ok();
        Ok((exists.then(|| commit.clone())).map(String::from))
    }
}

/// The workspace `kept` keeps, recorded as `new` says. A held worktree
/// runs no setup, since no agent works there.
fn restored_workspace(
    kept: Kept<'_>,
    new: NewRecord,
) -> super::super::workspace::NewWorkspace<'static> {
    let (parent, held_by, converts) = new.place.into_parts();
    super::super::workspace::NewWorkspace {
        options: crate::protocol::CreationOptions {
            name: Some(kept.name.clone()),
            skip_setup: kept.worktree.setup_skipped || held_by.is_some(),
            disposable: kept.disposable,
            ..Default::default()
        },
        id: new.id,
        worktree: new.worktree,
        parent,
        held_by,
        converts,
        ..Default::default()
    }
}

/// What a removal record keeps of one worktree, as its restore reads it:
/// the one the space worked in, or one it held.
#[derive(Clone, Copy)]
pub(crate) struct Kept<'a> {
    pub(crate) repository: &'a shoal_ids::repository_ids::RepositoryId,
    pub(crate) name: &'a shoal_protocol::space_names::SpaceName,
    pub(crate) worktree: &'a crate::model::KeptWorktree,
    /// A disposable space's worktree reopens on a branch of its own.
    pub(crate) disposable: bool,
}

impl<'a> Kept<'a> {
    /// The worktree the space of `removed` worked in.
    fn of(removed: &'a RemovedSpace, worktree: &'a crate::model::KeptWorktree) -> Result<Self> {
        Ok(Self {
            repository: removed.repository()?,
            name: &removed.name,
            worktree,
            disposable: removed.disposable,
        })
    }

    /// A worktree the space of `removed` held without working there, in
    /// the repository its checkpoint names, which need not be the space's.
    fn held(removed: &'a RemovedSpace, worktree: &'a crate::model::KeptWorktree) -> Self {
        Self {
            repository: &worktree.checkpoint.repository_id,
            name: &removed.name,
            worktree,
            disposable: false,
        }
    }
}
