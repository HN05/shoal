use super::super::checkpoints::RestoredFiles;
use super::{Configured, RecordedWorkspace, WorkspaceSource};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::EventCause;
use crate::workspace::ownership::CommonDir;
use crate::workspace::stack;
use crate::{
    config::modes::{BuildOutputs, ModeName},
    model::{Head, Repository, Workspace},
    protocol::CopySource,
    state::WorkspaceState,
};
use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::claims::{self, ClaimKind, Wanted};
use shoal_daemon_base::gates;
use shoal_ids::{
    checkpoint_numbers::CheckpointNumber, repository_ids::RepositoryId, space_ids::SpaceId,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::{BranchName, CommitId};
use shoal_store::State;
use shoal_store::Write;
use shoal_store::transitions::Transition;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingWorktree {
    source: PendingSource,
    git_profile: Option<String>,
    /// The settings of the new worktree must define the converted chat's mode
    /// before the workspace is ready.
    mode: Option<ModeName>,
    outputs: BuildOutputs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PendingSource {
    New {
        base: Option<PendingBase>,
        files: Option<CommitId>,
    },
    Existing {
        branch: crate::git::existing_branch::Branch,
        base: Option<PendingBase>,
    },
    Commit {
        head: CommitId,
        /// A snapshot of files to write over `head`, such as a replica's.
        files: Option<CommitId>,
    },
    /// The worktree starts at `head` instead of the commit it was recorded
    /// with, which an earlier try may have checked out already.
    Moved {
        head: CommitId,
    },
    Copy {
        workspace: SpaceId,
        checkpoint: Option<CheckpointNumber>,
    },
    /// The checkpoint names the restored worktree's ID, which the worktree
    /// keeps. A branch's diff compares with `base`.
    Restore {
        checkpoint: CheckpointNumber,
        base: Option<String>,
    },
    Outside {
        path: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PendingBase {
    Ref(String),
    Space(SpaceId),
}

impl PendingBase {
    fn revision(&self) -> Option<&str> {
        match self {
            Self::Ref(base) => Some(base),
            Self::Space(_) => None,
        }
    }
}

/// How a move of a pending worktree's plan went.
pub(in crate::workspace) enum PendingMove {
    Moved,
    /// The worktree exists, so the checkout itself moves.
    Created,
    /// A creation under way holds the claim and read the plan already.
    Creating,
}

enum Creation {
    Branch(WorkspaceSource, Option<RestoredFiles>),
    Commit(CommitId, Option<RestoredFiles>),
    Moved(CommitId),
    Copy(CopySource),
    Outside(PathBuf),
}

impl PendingWorktree {
    pub(super) fn of(
        (source, files, base_space): (WorkspaceSource, Option<CommitId>, Option<SpaceId>),
        git_profile: Option<&str>,
        (mode, outputs): (Option<ModeName>, BuildOutputs),
    ) -> Self {
        let pending_base = |base: Option<String>| match base_space {
            Some(space) => Some(PendingBase::Space(space)),
            None => base.map(PendingBase::Ref),
        };
        let source = match source {
            WorkspaceSource::New { base, .. } => PendingSource::New {
                base: pending_base(base),
                files,
            },
            WorkspaceSource::Existing {
                branch,
                base,
                restores: None,
            } => PendingSource::Existing {
                branch,
                base: pending_base(base),
            },
            WorkspaceSource::Existing {
                base,
                restores: Some(checkpoint),
                ..
            } => PendingSource::Restore { checkpoint, base },
        };
        let git_profile = git_profile.map(str::to_owned);
        Self {
            source,
            git_profile,
            mode,
            outputs,
        }
    }

    /// `mode` is set when the worktree converts a chat.
    pub(in crate::workspace) fn commit(
        (head, files): (CommitId, Option<CommitId>),
        git_profile: Option<&str>,
        (mode, outputs): (Option<ModeName>, BuildOutputs),
    ) -> Self {
        Self {
            source: PendingSource::Commit { head, files },
            git_profile: git_profile.map(str::to_owned),
            mode,
            outputs,
        }
    }

    pub(in crate::workspace) fn restore(
        checkpoint: CheckpointNumber,
        outputs: BuildOutputs,
    ) -> Self {
        let source = PendingSource::Restore {
            checkpoint,
            base: None,
        };
        Self {
            outputs,
            ..Self::from_source(source)
        }
    }

    /// `mode` is set when the worktree converts a chat.
    pub(in crate::workspace) fn outside(
        path: PathBuf,
        git_profile: Option<&str>,
        mode: Option<ModeName>,
    ) -> Self {
        Self {
            source: PendingSource::Outside { path },
            git_profile: git_profile.map(str::to_owned),
            mode,
            outputs: BuildOutputs::Seeded,
        }
    }

    /// `mode` is set when the worktree converts a chat.
    pub(in crate::workspace) fn copy(
        (workspace, checkpoint): (SpaceId, Option<CheckpointNumber>),
        git_profile: Option<&str>,
        (mode, outputs): (Option<ModeName>, BuildOutputs),
    ) -> Self {
        let source = PendingSource::Copy {
            workspace,
            checkpoint,
        };
        let git_profile = git_profile.map(str::to_owned);
        Self {
            source,
            git_profile,
            mode,
            outputs,
        }
    }

    fn revisions(&self) -> Vec<&str> {
        match &self.source {
            PendingSource::New { base, files } => {
                let files = files.as_ref().map(CommitId::as_str);
                let base = base.as_ref().and_then(PendingBase::revision);
                base.into_iter().chain(files).collect()
            }
            PendingSource::Existing { base, .. } => base
                .as_ref()
                .and_then(PendingBase::revision)
                .into_iter()
                .collect(),
            PendingSource::Restore { base, .. } => base.as_deref().into_iter().collect(),
            PendingSource::Commit { head, files } => {
                let files = files.as_ref().map(CommitId::as_str);
                std::iter::once(head.as_str()).chain(files).collect()
            }
            PendingSource::Moved { head } => vec![head.as_str()],
            PendingSource::Copy { .. } | PendingSource::Outside { .. } => Vec::new(),
        }
    }

    fn from_source(source: PendingSource) -> Self {
        Self {
            source,
            git_profile: None,
            mode: None,
            outputs: BuildOutputs::Seeded,
        }
    }

    fn takes_seed(&self) -> bool {
        self.outputs.is_seeded() && self.source.takes_seed()
    }

    fn seeded_revision(self) -> Option<SeededRevision> {
        match self.outputs {
            BuildOutputs::Seeded => self.source.seeded_revision(),
            BuildOutputs::Unused => None,
        }
    }
}

impl Spaces {
    pub async fn create_pending_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceSelector,
        worktree: Option<&shoal_ids::worktree_ids::WorktreeId>,
    ) -> Result<Workspace> {
        let workspace = self.workspace_at(workspace, worktree).await?;
        self.create_pending_worktree_of(daemon, workspace).await
    }

    pub(crate) async fn create_pending_worktree_of(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
    ) -> Result<Workspace> {
        let base = self.settle_pending_base(daemon, &workspace).await;
        let (repo, git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        // Read again under the Git gate, which a removal takes first.
        let workspace = self.reread(&workspace).await?;
        let recorded = self.claim_pending_worktree(&workspace).await?;
        if let Err(error) = base {
            let failed = self.record_creation(&workspace, Err(error)).await;
            if let Some(creation) = recorded.creation {
                creation.release().await?;
            }
            return failed;
        }
        self.create_recorded_worktree(daemon, &repo, recorded, git)
            .await
    }

    /// A failure leaves the workspace failed with its pending worktree, which a
    /// retried preparation creates.
    pub(in crate::workspace) async fn create_recorded_worktree(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        recorded: RecordedWorkspace,
        git: gates::Gate,
    ) -> Result<Workspace> {
        let RecordedWorkspace {
            workspace,
            creation,
        } = recorded;
        let creation = creation.context("worktree creation requires a recorded claim")?;
        let created = self
            .create_claimed_worktree(daemon, repo, &workspace, git)
            .await;
        creation.release().await?;
        created
    }

    async fn create_claimed_worktree(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        git: gates::Gate,
    ) -> Result<Workspace> {
        let PendingWorktree {
            source,
            git_profile,
            mode,
            outputs,
        } = rows::read_worktree(&self.store.state(), &workspace.repository.worktree.id)?
            .context("the claimed worktree has no creation plan")?;
        let git_profile = git_profile.as_deref();
        let (workspace, creation) = match self.prepared_creation(repo, workspace, source).await {
            Ok(prepared) => prepared,
            Err(error) => return self.record_creation(workspace, Err(error)).await,
        };
        let workspace = &workspace;
        let result = match creation {
            Creation::Copy(copied) => {
                return (self.create_pending_copy(
                    daemon,
                    repo,
                    workspace,
                    (&copied, outputs),
                    git_profile,
                    git,
                ))
                .await;
            }
            Creation::Outside(path) => {
                let copied = (path.as_path(), git_profile);
                (self.create_outside_copy(daemon, repo, workspace, copied)).await
            }
            // An earlier try created it, then failed to configure it.
            Creation::Branch(_, files) | Creation::Commit(_, files)
                if workspace.checkout.git_dir().is_some() =>
            {
                (self.reconfigure_worktree(daemon, workspace, files.as_ref(), git_profile)).await
            }
            Creation::Moved(head) if workspace.checkout.git_dir().is_some() => {
                (self.move_created_worktree(daemon, workspace, &head, git_profile)).await
            }
            Creation::Branch(source, files) => {
                (self.materialize_worktree(
                    daemon,
                    repo,
                    workspace,
                    source,
                    files.as_ref(),
                    git_profile,
                ))
                .await
            }
            Creation::Commit(head, files) => {
                let files = files.as_ref();
                (self.materialize_commit_worktree(
                    daemon,
                    repo,
                    workspace,
                    &head,
                    files,
                    git_profile,
                ))
                .await
            }
            Creation::Moved(head) => {
                (self.materialize_commit_worktree(
                    daemon,
                    repo,
                    workspace,
                    &head,
                    None,
                    git_profile,
                ))
                .await
            }
        };
        let result = self
            .with_mode(daemon, workspace, mode.as_ref(), result)
            .await;
        self.settle_creation(daemon, repo, workspace, (result, outputs), git)
            .await
    }

    async fn with_mode(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        mode: Option<&ModeName>,
        configured: Result<Configured>,
    ) -> Result<Configured> {
        match (configured, mode) {
            (Ok(configured), Some(mode)) => {
                (self.ensure_worktree_mode(daemon, workspace, mode).await).map(|()| configured)
            }
            (configured, _) => configured,
        }
    }

    /// The worktree's settings may differ from the checkout's on its branch.
    async fn ensure_worktree_mode(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        mode: &ModeName,
    ) -> Result<()> {
        let settings = daemon
            .settings()
            .workspace_settings_with_templates(workspace)
            .await?;
        self.ensure_local_mode(&settings, mode)
    }

    async fn prepared_creation(
        &self,
        repo: &Repository,
        workspace: &Workspace,
        source: PendingSource,
    ) -> Result<(Workspace, Creation)> {
        let common_dir = CommonDir::of(&repo.path);
        self.discard_unfinished_add(workspace, &common_dir).await?;
        let workspace = self.recover_git_dir(workspace, &common_dir).await?;
        let creation = self.creation(repo, &workspace, source).await?;
        Ok((workspace, creation))
    }

    async fn creation(
        &self,
        repo: &Repository,
        workspace: &Workspace,
        source: PendingSource,
    ) -> Result<Creation> {
        Ok(match source {
            PendingSource::New { base, files } => {
                let base = read_base(base)?;
                let files = carried_files(base.as_deref(), files)?;
                Creation::Branch(WorkspaceSource::New { base }, files)
            }
            PendingSource::Existing { branch, base } => Creation::Branch(
                WorkspaceSource::Existing {
                    branch,
                    base: read_base(base)?,
                    restores: None,
                },
                None,
            ),
            PendingSource::Commit { head, files } => {
                let files = carried_files(Some(head.as_str()), files)?;
                Creation::Commit(head, files)
            }
            PendingSource::Moved { head } => Creation::Moved(head),
            PendingSource::Copy {
                workspace,
                checkpoint,
            } => Creation::Copy(CopySource {
                workspace: SpaceSelector::Id(workspace),
                checkpoint,
            }),
            PendingSource::Restore { checkpoint, base } => {
                self.restore_creation(repo, workspace, checkpoint, base)
                    .await?
            }
            PendingSource::Outside { path } => Creation::Outside(path),
        })
    }

    async fn restore_creation(
        &self,
        repo: &Repository,
        workspace: &Workspace,
        number: CheckpointNumber,
        base: Option<String>,
    ) -> Result<Creation> {
        let id = workspace.repository.worktree.id.clone();
        let checkpoint = (self.store)
            .read(move |db| super::super::checkpoints::find(db, &id, number))
            .await?
            .with_context(|| {
                format!(
                    "checkpoint {number} of {}, which its restore opens, is gone",
                    workspace.name
                )
            })?;
        let files = RestoredFiles::of(&checkpoint);
        Ok(match &workspace.head {
            Head::Branch(name) => {
                create_reserved_branch(repo, name, &checkpoint.head).await?;
                let branch = crate::git::existing_branch::Branch {
                    name: name.clone(),
                    remote: None,
                };
                let source = WorkspaceSource::Existing {
                    branch,
                    base,
                    restores: None,
                };
                Creation::Branch(source, files)
            }
            Head::Commit(_) => Creation::Commit(checkpoint.head, files),
        })
    }

    /// Writes a restore's `files` into it again only once a checkpoint keeps
    /// what it holds.
    async fn reconfigure_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        files: Option<&RestoredFiles>,
        git_profile: Option<&str>,
    ) -> Result<Configured> {
        match files {
            Some(_) => self.keep_before_retry(daemon, workspace).await?,
            None => {
                let branch = workspace.branch().map(shoal_refs::BranchName::as_str);
                self.verify_checkout(daemon, workspace, branch).await?
            }
        }
        self.configure_worktree(daemon, workspace, files, git_profile)
            .await
    }

    /// The checkout moves before its configuration, which reads the settings
    /// committed at `head`.
    async fn move_created_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        head: &CommitId,
        git_profile: Option<&str>,
    ) -> Result<Configured> {
        self.verify_checkout(daemon, workspace, None).await?;
        crate::git::detached::move_to(&workspace.path, head.as_str()).await?;
        self.configure_worktree(daemon, workspace, None, git_profile)
            .await
    }

    pub(in crate::workspace) async fn keep_before_retry(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<()> {
        let branch = workspace.branch().map(shoal_refs::BranchName::as_str);
        self.verify_checkout(daemon, workspace, branch).await?;
        ensure!(
            !crate::git::status::operation_in_progress(&workspace.path).await?,
            "a Git operation is under way in workspace {}; finish or abort it first",
            workspace.name
        );
        let kept = self
            .checkpoint(
                daemon,
                workspace,
                crate::model::CheckpointCause::Refresh,
                None,
            )
            .await?;
        ensure!(
            !kept.files_omitted,
            "checkpoint {} could not keep {}'s unsaved files; commit or remove them first",
            kept.number,
            workspace.name
        );
        Ok(())
    }

    /// Has the pending worktree of the commit workspace `workspace` start at
    /// `commit` instead, unless a creation under way read its plan already.
    /// It reads the creation claim in the transaction that writes the plan,
    /// so a creation that takes the claim later reads the new commit, and
    /// none is refused for a claim the move held.
    ///
    /// The next creation moves a checkout that a failed one left.
    pub(in crate::workspace) async fn move_pending_commit(
        &self,
        workspace: &Workspace,
        commit: &CommitId,
    ) -> Result<PendingMove> {
        let name = workspace.name.clone();
        let (id, worktree) = (
            workspace.id.clone(),
            workspace.repository.worktree.id.clone(),
        );
        let commit = commit.clone();
        (self.store)
            .write(move |tx| {
                if claims::records::held(&tx.state(), ClaimKind::Creation, worktree.as_str()) {
                    return Ok(PendingMove::Creating);
                }
                let Some(plan) = rows::read_worktree(&tx.state(), &worktree)? else {
                    return Ok(PendingMove::Created);
                };
                match &plan.source {
                    PendingSource::Commit { files: None, .. } | PendingSource::Moved { .. } => {}
                    // The files are a snapshot over the commit it starts at.
                    PendingSource::Commit { files: Some(_), .. } => {
                        bail!("{name} starts with a snapshot's files")
                    }
                    _ => bail!("{name} does not start at a commit"),
                }
                let source = PendingSource::Moved {
                    head: commit.clone(),
                };
                rows::put(tx, &worktree, &PendingWorktree { source, ..plan });
                super::super::commits::set_starting_commit(tx, &id, commit);
                Ok(PendingMove::Moved)
            })
            .await
    }

    /// Whether a creation of the worktree of `workspace` is under way.
    pub(in crate::workspace) async fn creating(&self, workspace: &Workspace) -> Result<bool> {
        let worktree = workspace.repository.worktree.id.as_str();
        self.claims.is_claimed(ClaimKind::Creation, worktree).await
    }

    /// Refuses one that another operation, such as a removal, holds.
    pub(in crate::workspace) async fn claim_pending_worktree(
        &self,
        workspace: &Workspace,
    ) -> Result<RecordedWorkspace> {
        let name = workspace.name.clone();
        let worktree = workspace.repository.worktree.id.clone();
        let workspace = workspace.clone();
        let wanted = Wanted::exclusive(ClaimKind::Creation, [&worktree]);
        let (creation, ()) = self
            .claims
            .try_take_recorded(wanted, move |tx, _| {
                let Some(_plan) = rows::read_worktree(&tx.state(), &worktree)? else {
                    bail!("{name} already has its worktree");
                };
                let from = [WorkspaceState::Preparing, WorkspaceState::Failed];
                match crate::workspace::lifecycle::move_to(
                    tx,
                    &worktree,
                    &from,
                    WorkspaceState::Preparing,
                    None,
                )? {
                    Transition::Moved => Ok(Some(())),
                    Transition::Stale(_) | Transition::Gone => {
                        bail!("another operation holds {name}")
                    }
                }
            })
            .await?
            .context("another attempt is creating the workspace's worktree")?;
        Ok(RecordedWorkspace {
            workspace,
            creation: Some(creation),
        })
    }
}

pub fn awaits_seeded_worktree(state: &State, id: &SpaceId) -> Result<bool> {
    Ok(rows::read(state, id)?.is_some_and(|plan| plan.takes_seed()))
}

/// None for a worktree whose revision is read only at its creation, such as a
/// stacked branch's.
pub fn seeded_revision(state: &State, id: &SpaceId) -> Result<Option<SeededRevision>> {
    Ok(rows::read(state, id)?.and_then(PendingWorktree::seeded_revision))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeededRevision {
    DefaultBranch,
    Named(String),
}

#[cfg(any(test, feature = "test-support"))]
pub fn pending_copy_source(state: &State, id: &SpaceId) -> Result<Option<SpaceId>> {
    Ok(rows::read(state, id)?.and_then(|plan| match plan.source {
        PendingSource::Copy { workspace, .. } => Some(workspace),
        _ => None,
    }))
}

impl PendingSource {
    /// A copy of a live worktree, or of one outside Shoal, takes that
    /// worktree's files instead.
    fn takes_seed(&self) -> bool {
        !matches!(
            self,
            Self::Copy {
                checkpoint: None,
                ..
            } | Self::Outside { .. }
        )
    }

    fn seeded_revision(self) -> Option<SeededRevision> {
        match self {
            Self::New { base: None, .. } => Some(SeededRevision::DefaultBranch),
            Self::New {
                base: Some(PendingBase::Ref(base)),
                ..
            } => Some(SeededRevision::Named(base)),
            Self::Commit { head, .. } | Self::Moved { head } => {
                Some(SeededRevision::Named(head.to_string()))
            }
            Self::New { .. }
            | Self::Existing { .. }
            | Self::Restore { .. }
            | Self::Copy { .. }
            | Self::Outside { .. } => None,
        }
    }
}

pub(crate) fn awaited_spaces(state: &State, id: &SpaceId) -> Vec<SpaceId> {
    let Ok(Some(plan)) = rows::read(state, id) else {
        return Vec::new();
    };
    match plan.source {
        PendingSource::New { base, .. } | PendingSource::Existing { base, .. } => match base {
            Some(PendingBase::Space(space)) => vec![space],
            Some(PendingBase::Ref(_)) | None => Vec::new(),
        },
        PendingSource::Copy { workspace, .. } => vec![workspace],
        _ => Vec::new(),
    }
}

pub fn pending_revisions(state: &State, repository: &RepositoryId) -> Result<Vec<String>> {
    let plans = rows::of_repository(state, repository)?;
    Ok((plans.iter())
        .flat_map(|plan| plan.revisions().into_iter().map(str::to_owned))
        .collect())
}

impl Spaces {
    pub(crate) async fn pending_base_space(&self, id: &SpaceId) -> Result<Option<SpaceId>> {
        Ok(match self.pending_base(id).await? {
            Some(PendingBase::Space(space)) => Some(space),
            Some(PendingBase::Ref(_)) | None => None,
        })
    }

    pub(in crate::workspace) async fn pending_base_ref(
        &self,
        id: &SpaceId,
    ) -> Result<Option<String>> {
        Ok(match self.pending_base(id).await? {
            Some(PendingBase::Ref(base)) => Some(base),
            Some(PendingBase::Space(_)) | None => None,
        })
    }

    pub(in crate::workspace) async fn pending_copy_source(
        &self,
        id: &SpaceId,
    ) -> Result<Option<SpaceId>> {
        let plan = rows::read(&self.store.state(), id)?;
        Ok(plan.and_then(|plan| match plan.source {
            PendingSource::Copy {
                workspace,
                checkpoint: None,
            } => Some(workspace),
            _ => None,
        }))
    }

    async fn pending_base(&self, id: &SpaceId) -> Result<Option<PendingBase>> {
        let plan = rows::read(&self.store.state(), id)?;
        Ok(plan.and_then(|plan| match plan.source {
            PendingSource::New { base, .. } | PendingSource::Existing { base, .. } => base,
            _ => None,
        }))
    }
}

/// The caller holds the item claims of both. A plan that no longer waits for
/// `space` is left as it is.
pub(in crate::workspace) fn start_on_space_branch(
    tx: &Write<'_>,
    id: &SpaceId,
    space: &SpaceId,
    branch: &BranchName,
) -> Result<()> {
    let Some(mut pending) = rows::read(&tx.state(), id)? else {
        return Ok(());
    };
    let (PendingSource::New { base, .. } | PendingSource::Existing { base, .. }) =
        &mut pending.source
    else {
        return Ok(());
    };
    if base.as_ref() != Some(&PendingBase::Space(space.clone())) {
        return Ok(());
    }
    *base = Some(PendingBase::Ref(branch.to_string()));
    rows::write(tx, id, &pending)?;
    stack::stack_unless_stacked(tx, id, space, EventCause::Manual)
}

fn read_base(base: Option<PendingBase>) -> Result<Option<String>> {
    match base {
        Some(PendingBase::Space(space)) => bail!("the branch of base space {space} was never read"),
        Some(PendingBase::Ref(base)) => Ok(Some(base)),
        None => Ok(None),
    }
}

fn carried_files(base: Option<&str>, files: Option<CommitId>) -> Result<Option<RestoredFiles>> {
    let Some(snapshot) = files.filter(|files| base != Some(files.as_str())) else {
        return Ok(None);
    };
    let base = base.context("a new branch that starts with carried files names its base")?;
    Ok(Some(RestoredFiles {
        head: CommitId::from(base),
        snapshot,
    }))
}

pub(crate) mod carried;
pub(crate) mod rows;

pub(in crate::workspace) fn restored_checkpoint(
    state: &State,
    id: &shoal_ids::worktree_ids::WorktreeId,
) -> Result<Option<CheckpointNumber>> {
    let plan = rows::read_worktree(state, id)?;
    Ok(plan.and_then(|plan| match plan.source {
        PendingSource::Restore { checkpoint, .. } => Some(checkpoint),
        _ => None,
    }))
}

/// An earlier, cut-short try may have created it; the record reserved the name,
/// which no branch had then.
async fn create_reserved_branch(
    repo: &Repository,
    branch: &BranchName,
    head: &CommitId,
) -> Result<()> {
    if !crate::git::ref_exists(&repo.path, &crate::git::local_ref(branch)).await? {
        crate::git::branch::create(&repo.path, branch, head.as_str()).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
