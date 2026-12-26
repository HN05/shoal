mod unborn;

use crate::Spaces;
use crate::daemon::Daemon;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::Read;
use shoal_store::workspace_records::{StoredCopy, StoredHead};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use shoal_refs::{BranchName, CommitId};

use super::super::workspace::{
    NewWorkspace,
    checkpoints::RestoredFiles,
    creation::{Configured, PendingWorktree, creates_branch, creates_branch_at},
};
use crate::{
    config::modes::BuildOutputs,
    git,
    model::{
        Base, Checkout, Checkpoint, CheckpointCause, CopiedFrom, Head, Repository, Space, Workspace,
    },
    protocol::{CopyOrigin, CopySource},
    state::WorkspaceState,
};
use shoal_daemon_base::gates;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::space_names::SpaceSelector;

struct Copied {
    source: SpaceId,
    checkpoint: Option<CheckpointNumber>,
    base: Option<Base>,
    base_branch: Option<BranchName>,
}

pub(super) struct Source {
    workspace_id: SpaceId,
    repository_id: RepositoryId,
    name: String,
    branch: Option<BranchName>,
    base: Option<Base>,
    base_branch: Option<BranchName>,
    head: CommitId,
    files: SourceFiles,
}

/// A pending copy's files are copied as they are once its worktree is created,
/// so they are checked then.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FilesCheck {
    Now,
    AtCreation,
}

/// Whether a workspace in `state` becomes ready on its own, so a pending
/// copy of it waits for it rather than failing.
fn becomes_ready(state: WorkspaceState) -> bool {
    matches!(state, WorkspaceState::Preparing | WorkspaceState::Stopping)
}

enum SourceFiles {
    /// A live workspace's worktree, whose copy caches the copy takes too.
    Worktree { path: PathBuf, worktree: WorktreeId },
    Checkpoint {
        number: CheckpointNumber,
        commit: CommitId,
    },
}

impl Source {
    pub(super) fn name(&self) -> &str {
        &self.name
    }

    /// Nothing is built from the copied workspace's name.
    fn copy_name(&self) -> String {
        let short = self.head.abbreviated(7);
        format!(
            "{}-copy",
            self.branch.as_ref().map_or(short, BranchName::as_str)
        )
    }

    fn checkpoint(&self) -> Option<CheckpointNumber> {
        match self.files {
            SourceFiles::Worktree { .. } => None,
            SourceFiles::Checkpoint { number, .. } => Some(number),
        }
    }
}

impl Spaces {
    pub(super) async fn live_copy_source(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Source> {
        let workspace = self.workspace_by_id(id).await?;
        self.files_source(daemon, workspace, FilesCheck::Now).await
    }

    pub(super) async fn source_unchanged(
        &self,
        source: &Source,
        copied: &CopiedFrom,
    ) -> Result<bool> {
        let SourceFiles::Worktree { path, .. } = &source.files else {
            return Ok(false);
        };
        if source.head != copied.head || git::checkpoint::index_tree(path).await? != copied.index {
            return Ok(false);
        }
        let message = format!("Shoal comparison of {} with its copy", source.name);
        let now = git::checkpoint::snapshot(path, &message, git::checkpoint::Files::All).await?;
        git::checkpoint::same_files(path, copied.commit.as_str(), now.commit.as_str()).await
    }

    pub(super) async fn copy_again(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        source: &Source,
    ) -> Result<()> {
        let SourceFiles::Worktree { path, worktree } = &source.files else {
            anyhow::bail!("only a live workspace's files are copied again");
        };
        let kept = self
            .checkpoint(daemon, workspace, CheckpointCause::Refresh, None)
            .await?;
        git::copy::refill(path, &workspace.path, &source.head)
            .await
            .with_context(|| {
                format!(
                    "copying {}'s files into {} again failed; shoal restore {} --checkpoint {} returns it to what it held",
                    source.name, workspace.name, shoal_selectors::Selector::from(workspace.number), kept.number
                )
            })?;
        clone_cache_copies(repo, worktree, &workspace.repository.worktree.id).await?;
        self.record_copy_checkpoint(daemon, workspace, source).await
    }

    /// A source that is gone or failed fails the copy's creation instead.
    pub async fn unready_copy_source(&self, id: &SpaceId) -> Result<Option<SpaceName>> {
        let Some(source) = self.pending_copy_source(id).await? else {
            return Ok(None);
        };
        let source = self.find_space(&source).await?;
        Ok(match source.map(Space::into_workspace) {
            Some(Ok(workspace)) if becomes_ready(workspace.state) => Some(workspace.name),
            _ => None,
        })
    }

    pub(super) fn removed_source_name(&self, id: &SpaceId) -> Option<String> {
        let state = self.store.state();
        let source = shoal_store::workspace_records::stored(&state, id)?
            .copy?
            .from;
        let removed = crate::restore::records::stored(&state, &source)?;
        Some(removed.name.to_string())
    }

    pub async fn copy_origin(&self, source: &CopySource) -> Result<CopyOrigin> {
        // Only a checkpoint is copied from a workspace no space here is.
        if source.checkpoint.is_some() && !self.holds_space(&source.workspace).await? {
            let removed = self.removed_space(&source.workspace).await?;
            let repository = removed.repository()?.clone();
            return Ok(CopyOrigin {
                workspace: removed.space_id,
                repository,
            });
        }
        let workspace = self.workspace(&source.workspace).await?;
        Ok(CopyOrigin {
            repository: workspace.repository_id().clone(),
            workspace: workspace.id,
        })
    }

    /// A pending copy's worktree waits in its record for its preparation, which
    /// checks the files it copies then.
    pub async fn create_copy(
        &self,
        daemon: &dyn Daemon,
        repository: crate::repository::Selector,
        source: &CopySource,
        branch: Option<String>,
        new: NewWorkspace<'_>,
    ) -> Result<Workspace> {
        self.ensure_parent_repository(daemon, &repository, &new.parent)
            .await?;
        let (repo, git) = daemon.repositories().lock_repository(repository).await?;
        self.create_copy_in(daemon, &repo, source, branch, new, git)
            .await
    }

    /// As [`Self::create_copy`] does, in `repo`, under its Git gate `git`.
    pub(crate) async fn create_copy_in(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        source: &CopySource,
        branch: Option<String>,
        new: NewWorkspace<'_>,
        git: gates::Gate,
    ) -> Result<Workspace> {
        let pending = new.pending;
        let check = if pending {
            FilesCheck::AtCreation
        } else {
            FilesCheck::Now
        };
        let workspace = match self.unborn_source(source, check).await? {
            Some(unborn) => (self.record_unborn_copy(daemon, repo, &unborn, branch, new)).await?,
            None => {
                let source = self.copy_source(daemon, source, check).await?;
                ensure!(
                    source.repository_id == repo.id,
                    "workspace {} belongs to another repository",
                    source.name
                );
                (self.record_copy(daemon, repo, &source, branch, new)).await?
            }
        };
        if pending {
            return self.workspace_by_id(&workspace.workspace.id).await;
        }
        self.create_recorded_worktree(daemon, repo, workspace, git)
            .await
    }

    pub(super) async fn create_pending_copy(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        (copied, outputs): (&CopySource, BuildOutputs),
        git_profile: Option<&str>,
        git: gates::Gate,
    ) -> Result<Workspace> {
        let source = match self.copy_source(daemon, copied, FilesCheck::Now).await {
            Ok(source) => source,
            Err(error) => return self.record_creation(workspace, Err(error)).await,
        };
        if workspace.checkout.base().is_none()
            && let Err(error) = self.record_unborn_copy_base(workspace, &source).await
        {
            return self.record_creation(workspace, Err(error)).await;
        }
        let result = match workspace.checkout.git_dir() {
            // An earlier try created it, then failed to fill or configure it.
            Some(_) => {
                self.refill_copy_worktree(daemon, repo, workspace, &source, git_profile)
                    .await
            }
            None => {
                (self.materialize_copy_worktree(daemon, repo, workspace, &source, git_profile))
                    .await
            }
        };
        self.settle_copy(daemon, repo, workspace, &source, (result, outputs), git)
            .await
    }

    async fn settle_copy(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        source: &Source,
        materialized: (Result<Configured>, BuildOutputs),
        git: gates::Gate,
    ) -> Result<Workspace> {
        drop(git);
        let seeded = self
            .seed_worktree(daemon, repo, workspace, materialized)
            .await;
        let started = self
            .record_copy_start(daemon, workspace, source, seeded)
            .await;
        self.record_creation(workspace, started).await
    }

    /// The commit on its HEAD keeps the files a copy starts with, ignored ones
    /// excepted, as a copy on another machine starts from them.
    pub async fn copy_snapshot(
        &self,
        daemon: &dyn Daemon,
        request: &CopySource,
    ) -> Result<(CommitId, CommitId)> {
        let source = self.copy_source(daemon, request, FilesCheck::Now).await?;
        Ok(match source.files {
            // The commit it takes sits on the HEAD it reads then.
            SourceFiles::Worktree { path, .. } => {
                let message = format!("Shoal copy of {} for another machine", source.name);
                let snapshot =
                    git::checkpoint::snapshot(&path, &message, git::checkpoint::Files::All).await?;
                (snapshot.head, snapshot.commit)
            }
            SourceFiles::Checkpoint { commit, .. } => (source.head, commit),
        })
    }

    pub async fn copy_head(&self, daemon: &dyn Daemon, request: &CopySource) -> Result<CommitId> {
        let source = self
            .copy_source(daemon, request, FilesCheck::AtCreation)
            .await?;
        Ok(source.head)
    }

    pub async fn copied_repository(&self, request: &CopySource) -> Result<RepositoryId> {
        match self.workspace(&request.workspace).await {
            Ok(workspace) => Ok(workspace.repository_id().clone()),
            Err(error) => match request.checkpoint {
                Some(_) => {
                    let removed = self.removed_space(&request.workspace).await?;
                    Ok(removed.repository()?.clone())
                }
                None => Err(error),
            },
        }
    }

    async fn copy_source(
        &self,
        daemon: &dyn Daemon,
        request: &CopySource,
        check: FilesCheck,
    ) -> Result<Source> {
        match self.workspace(&request.workspace).await {
            Ok(workspace) => match request.checkpoint {
                Some(number) => self.live_checkpoint_source(workspace, number).await,
                None => self.files_source(daemon, workspace, check).await,
            },
            Err(error) => match request.checkpoint {
                Some(number) => self.removed_source(&request.workspace, number).await,
                None => Err(error),
            },
        }
    }

    async fn files_source(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
        check: FilesCheck,
    ) -> Result<Source> {
        let awaited = check == FilesCheck::AtCreation && becomes_ready(workspace.state);
        ensure!(
            workspace.state == WorkspaceState::Ready || awaited,
            "workspace {} is {}; copy it once it is ready",
            workspace.name,
            workspace.state
        );
        let git_dir = self.verified_git_dir(daemon, &workspace).await?;
        if check == FilesCheck::Now {
            ensure_copyable(&workspace, &git_dir).await?;
        }
        let head = git::resolve_commit(&workspace.path, "HEAD", git::run_isolated).await?;
        let files = SourceFiles::Worktree {
            path: workspace.path.clone(),
            worktree: workspace.repository.worktree.id.clone(),
        };
        Ok(live_source(workspace, head, files))
    }

    async fn live_checkpoint_source(
        &self,
        workspace: Workspace,
        number: CheckpointNumber,
    ) -> Result<Source> {
        let worktree = &workspace.repository.worktree.id;
        let checkpoint = self
            .copied_checkpoint((&workspace.id, worktree), &workspace.name, number)
            .await?;
        let files = SourceFiles::Checkpoint {
            number,
            commit: checkpoint.commit,
        };
        Ok(live_source(workspace, checkpoint.head, files))
    }

    async fn removed_source(
        &self,
        selector: &SpaceSelector,
        number: CheckpointNumber,
    ) -> Result<Source> {
        let removed = self.claim_removed_space(selector).await?;
        let kept = removed.kept_worktree()?.clone();
        let worktree = &kept.checkpoint.worktree_id;
        let checkpoint = self
            .copied_checkpoint((&removed.space_id, worktree), &removed.name, number)
            .await?;
        let repository_id = removed.repository()?.clone();
        let base_branch = (kept.base.as_ref())
            .and_then(|base| base.reference.as_deref())
            .and_then(git::strip_local)
            .map(str::to_owned);
        Ok(Source {
            workspace_id: removed.space_id,
            repository_id,
            name: removed.name.into(),
            branch: checkpoint.branch,
            base: kept.base,
            base_branch: base_branch.map(BranchName::from),
            head: checkpoint.head,
            files: SourceFiles::Checkpoint {
                number,
                commit: checkpoint.commit,
            },
        })
    }

    async fn copied_checkpoint(
        &self,
        (id, worktree): (&SpaceId, &WorktreeId),
        name: &str,
        number: CheckpointNumber,
    ) -> Result<Checkpoint> {
        let (id, worktree) = (id.to_owned(), worktree.to_owned());
        let (checkpoint, space) = (self.store)
            .read(move |db| {
                let checkpoint = super::checkpoints::find(db, &worktree, number)?;
                Ok((checkpoint, shoal_store::spaces::shown(db.state(), &id)))
            })
            .await?;
        let Some(checkpoint) = checkpoint else {
            anyhow::bail!(
                "workspace {name} has no checkpoint {number}; shoal restore {space} lists them"
            );
        };
        ensure!(
            !checkpoint.files_omitted,
            "checkpoint {number} of {name} could not keep its unsaved files, so it cannot start a copy"
        );
        Ok(checkpoint)
    }

    /// The caller holds the repository's Git gate.
    async fn record_copy(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        source: &Source,
        branch: Option<String>,
        new: NewWorkspace<'_>,
    ) -> Result<super::creation::RecordedWorkspace> {
        let requested = branch.unwrap_or_else(|| source.copy_name());
        // A copy of a workspace whose creation recorded no base starts at
        // its source's HEAD.
        let base = (source.base.clone()).unwrap_or_else(|| Base {
            commit: source.head.clone(),
            reference: None,
        });
        let copied = Copied {
            source: source.workspace_id.clone(),
            checkpoint: source.checkpoint(),
            base: Some(base),
            base_branch: source.base_branch.clone(),
        };
        self.insert_copy(daemon, repo, requested, copied, new).await
    }

    async fn insert_copy(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        requested: String,
        copied: Copied,
        new: NewWorkspace<'_>,
    ) -> Result<super::creation::RecordedWorkspace> {
        shoal_refs::check_branch_name(&requested)?;
        let branch = self.available_branch(repo, &requested).await?;
        ensure!(
            !new.exact_branch || branch == requested,
            "branch {requested} conflicts with an existing branch or workspace; name another"
        );
        let head = Head::Branch(branch);
        let name = match &new.options.name {
            Some(given) => given.checked()?,
            None => SpaceName::derive(&requested, "workspace"),
        };
        let chosen = new.path.is_none();
        let path = self
            // The directory takes its own suffix, never the branch's.
            .new_workspace_path(daemon, repo, &requested, new.path.clone())
            .await?;
        let base_branch = head.branch().and(copied.base_branch);
        let id = new.record_id();
        let mut record = Workspace::record(
            id,
            repo.id.clone(),
            name,
            path,
            head,
            WorkspaceState::Preparing,
        );
        record.checkout = Checkout::Pending {
            base: copied.base,
            git_dir: None,
        };
        record.setup_skipped = new.options.skip_setup;
        record.labels = new.options.labels.clone();
        record.disposable = new.options.disposable;
        let NewWorkspace {
            git_profile,
            parent,
            converts,
            pending,
            held_by,
            access,
            outputs,
            ..
        } = new;
        let mode = (converts.as_ref()).and_then(|converting| converting.mode().cloned());
        let source = (copied.source, copied.checkpoint);
        let plan = PendingWorktree::copy(source, git_profile, (mode, outputs));
        let place = super::commits::NewPlace::of(converts, held_by, (parent, access));
        let placement = self.placement(daemon, place).await?;
        let plan = super::creation::WorktreePlan::pending(plan, pending);
        (self.insert_placed(daemon, record, base_branch, placement, (plan, chosen))).await
    }

    async fn materialize_copy_worktree(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        source: &Source,
        git_profile: Option<&str>,
    ) -> Result<Configured> {
        match &source.files {
            SourceFiles::Worktree { path, worktree } => {
                let source = (path.as_path(), worktree, &source.head);
                self.clone_source(daemon, repo, workspace, source, git_profile)
                    .await
            }
            SourceFiles::Checkpoint { commit, .. } => {
                let files = checkpoint_files(&source.head, commit);
                self.check_out_copy(daemon, repo, workspace, &files, git_profile)
                    .await
            }
        }
    }

    /// Refills only once the worktree verifies as the one Git created for it,
    /// still on its recorded branch or detached, and a checkpoint keeps what it
    /// holds.
    async fn refill_copy_worktree(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        source: &Source,
        git_profile: Option<&str>,
    ) -> Result<Configured> {
        self.keep_before_retry(daemon, workspace).await?;
        match &source.files {
            SourceFiles::Worktree { path, worktree } => {
                git::copy::refill(path, &workspace.path, &source.head).await?;
                clone_cache_copies(repo, worktree, &workspace.repository.worktree.id).await?;
                self.configure_clone(daemon, workspace, git_profile).await
            }
            SourceFiles::Checkpoint { commit, .. } => {
                rewind_copy(workspace, &checkpoint_files(&source.head, commit)).await?;
                self.configure_worktree(daemon, workspace, None, git_profile)
                    .await
            }
        }
    }

    async fn record_copy_start(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        source: &Source,
        seeded: Result<bool>,
    ) -> Result<bool> {
        let needs_setup = seeded?;
        self.record_copy_checkpoint(daemon, workspace, source)
            .await?;
        Ok(needs_setup)
    }

    async fn record_copy_checkpoint(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        source: &Source,
    ) -> Result<()> {
        let starting = self
            .checkpoint(daemon, workspace, CheckpointCause::Start, None)
            .await?;
        let index = git::checkpoint::index_tree(&workspace.path).await?;
        self.record_copied_from(&workspace.id, source, starting.number, index)
            .await
    }

    /// The source's ignored files and copy caches take the place of the seed
    /// build and `setup.copy_ignored`.
    async fn clone_source(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        (source, source_worktree, head): (&Path, &WorktreeId, &CommitId),
        git_profile: Option<&str>,
    ) -> Result<Configured> {
        let path = &workspace.path;
        let new_branch = creates_branch_at(repo, workspace, head.as_str()).await?;
        let branch = workspace.branch();
        git::copy::add_worktree(&repo.path, path, branch, head.as_str(), new_branch).await?;
        // Recorded before the files are cloned, so a restart can verify and
        // remove the worktree.
        self.record_worktree_identity(workspace).await?;
        git::copy::fill(source, path, head).await?;
        let worktree = &workspace.repository.worktree.id;
        clone_cache_copies(repo, source_worktree, worktree).await?;
        self.configure_clone(daemon, workspace, git_profile).await
    }

    /// The copy holds its live source's files, ignored ones included, so it
    /// takes no seed build.
    async fn configure_clone(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        git_profile: Option<&str>,
    ) -> Result<Configured> {
        let config = self.config.current();
        if let Some(name) = git_profile {
            let profile = config.machine.git_profiles.profile(name)?;
            crate::git::profile::apply(&workspace.path, profile).await?;
        }
        let settings = daemon
            .settings()
            .workspace_settings_from(&config, workspace)
            .await?;
        Ok(Configured {
            needs_setup: settings.setup.command.is_some() || settings.hooks.pre_setup.is_some(),
            seed: None,
        })
    }

    async fn check_out_copy(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        files: &RestoredFiles,
        git_profile: Option<&str>,
    ) -> Result<Configured> {
        match workspace.branch() {
            Some(branch) => {
                let new_branch = creates_branch(repo, workspace).await?;
                let head = new_branch.then_some(files.head.as_str());
                git::worktree::add(&repo.path, &workspace.path, branch, head).await?
            }
            None => {
                git::detached::add_workspace(&repo.path, &workspace.path, files.head.as_str())
                    .await?
            }
        }
        self.configure_worktree(daemon, workspace, Some(files), git_profile)
            .await
    }

    async fn record_copied_from(
        &self,
        id: &SpaceId,
        source: &Source,
        starting: CheckpointNumber,
        index: String,
    ) -> Result<()> {
        let copy = StoredCopy {
            from: source.workspace_id.clone(),
            checkpoint: source.checkpoint(),
            starting_checkpoint: starting,
            index,
        };
        let (id, head) = (id.to_owned(), source.head.clone());
        self.store
            .write(move |db| {
                super::record::update(db, &id, |stored| stored.copy = Some(copy))?;
                crate::spaces::records::update_workspace(db, &id, |row| {
                    if let StoredHead::Commit { commit, .. } = &mut row.head {
                        *commit = head;
                    }
                });
                Ok(())
            })
            .await
    }
}

fn checkpoint_files(head: &CommitId, commit: &CommitId) -> RestoredFiles {
    RestoredFiles {
        head: head.clone(),
        snapshot: commit.clone(),
    }
}

async fn rewind_copy(workspace: &Workspace, files: &RestoredFiles) -> Result<()> {
    let (path, head, snapshot) = (
        &workspace.path,
        files.head.as_str(),
        files.snapshot.as_str(),
    );
    let unkept = git::checkpoint::unkept_collisions(path, head, snapshot).await?;
    ensure!(
        unkept.is_empty(),
        "copying the checkpoint into {} again would overwrite files no checkpoint keeps; move them first: {}",
        workspace.name,
        unkept.join(", ")
    );
    git::checkpoint::rewind(path, head, snapshot).await
}

async fn ensure_copyable(workspace: &Workspace, git_dir: &Path) -> Result<()> {
    let (name, path) = (&workspace.name, &workspace.path);
    ensure!(
        !git::status::operation_in_progress_at(path, git_dir).await?,
        "a Git operation is under way in {name}; copy it once it is finished or aborted"
    );
    if git::checkpoint::unsaved_bytes(path).await?.is_none() {
        let unkept = crate::inspection::unkept_files(path).await?;
        bail!("{name} holds {unkept}, whose files a copy cannot record");
    }
    let shared = git::copy::shared_metadata(path).await?;
    ensure!(
        shared.is_empty(),
        "{name} holds submodules or worktrees whose Git metadata a copy would share: {}",
        shared.join(", ")
    );
    Ok(())
}

/// The copy caches of the worktree `copy` replaced by clones of those of
/// the worktree `source`. Removing the copy's worktree deletes them.
async fn clone_cache_copies(
    repo: &Repository,
    source: &WorktreeId,
    copy: &WorktreeId,
) -> Result<()> {
    let caches = shoal_core::caches::Layout::of(repo);
    let (from, to) = (caches.private(source), caches.private(copy));
    let copy = copy.clone();
    shoal_core::fsutil::off_runtime::run(move || caches.remove_private(&copy)).await?;
    if from.symlink_metadata().is_err() {
        return Ok(());
    }
    let created = to.clone();
    shoal_core::fsutil::off_runtime::run(move || {
        std::fs::create_dir_all(&created).with_context(|| format!("create {}", created.display()))
    })
    .await?;
    shoal_core::fsutil::copy::clone_worktree(&from, &to).await
}

fn live_source(workspace: Workspace, head: CommitId, files: SourceFiles) -> Source {
    Source {
        repository_id: workspace.repository_id().clone(),
        workspace_id: workspace.id,
        name: workspace.name.into(),
        branch: workspace.repository.worktree.branch().cloned(),
        base: workspace.repository.worktree.checkout.base().cloned(),
        base_branch: (workspace
            .repository
            .worktree
            .base_worktree
            .and_then(|base| base.worktree.branch)),
        head,
        files,
    }
}

pub(super) fn load(db: &Read<'_>, workspace: &mut Workspace) -> Result<()> {
    let stored = shoal_store::workspace_records::stored(db.state(), &workspace.id);
    let Some(copy) = stored.and_then(|stored| stored.copy) else {
        workspace.copied_from = None;
        return Ok(());
    };
    let worktree = &workspace.repository.worktree.id;
    let Some(start) = super::checkpoints::find(db, worktree, copy.starting_checkpoint)? else {
        workspace.copied_from = None;
        return Ok(());
    };
    workspace.copied_from = Some(CopiedFrom {
        workspace: super::stack::workspace_ref(db.state(), &copy.from),
        checkpoint: copy.checkpoint,
        starting_checkpoint: copy.starting_checkpoint,
        head: start.head,
        commit: start.commit,
        index: copy.index,
    });
    Ok(())
}

#[cfg(test)]
mod tests;
