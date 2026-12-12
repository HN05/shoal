//! Recording a new workspace, and creating, configuring and settling its
//! worktree.

use super::super::{
    tree,
    workspace::{
        NewWorktreeOptions, availability, branches, checkpoints, ownership::claims_git_dir, stack,
    },
};
use super::base_space::NamedBase;
use crate::Spaces;
use crate::daemon::Daemon;
use crate::{
    config::{Config, modes::ModeName},
    fsutil::off_runtime,
    git::{self, default_branch::DefaultBranchLookup},
    model::{Head, Repository, Workspace},
    protocol::CreationOptions,
    state::WorkspaceState,
    {spaces, store},
};
use anyhow::{Context, Result, bail, ensure};
#[cfg(any(test, feature = "test-support"))]
pub use pending::pending_copy_source;
pub(super) use pending::{PendingWorktree, start_on_space_branch};
pub use pending::{awaits_seeded_worktree, pending_revisions};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_daemon_base::gates;
use shoal_ids::{
    checkpoint_numbers::CheckpointNumber,
    space_ids::{SpaceId, SpaceNumber},
    worktree_ids::WorktreeId,
};
use shoal_protocol::space_names::SpaceName;
use shoal_refs::{BranchName, CommitId};
use shoal_store::Write;
use shoal_store::transitions::Transition;
use shoal_store::workspace_records::StoredBase;

#[derive(Debug)]
pub struct NewWorkspace<'a> {
    pub git_profile: Option<&'a str>,
    pub path: Option<std::path::PathBuf>,
    pub options: CreationOptions,
    /// The space it goes below, a chat or a workspace. It is recorded with
    /// the workspace, so one whose creation fails is still below it.
    pub parent: SpaceId,
    /// The chat it replaces, taking its ID, number, name and place in the
    /// tree, instead of going below `parent`.
    pub converts: Option<Box<dyn ReplacedChat>>,
    /// The new branch takes exactly the requested name: a taken name refuses
    /// instead of getting a suffix.
    pub exact_branch: bool,
    /// The ID it keeps, as a restored space does; a new one otherwise.
    pub id: Option<SpaceId>,
    /// The ID its worktree keeps, as a restored worktree does, which its
    /// checkpoints name; a new one otherwise.
    pub worktree: Option<WorktreeId>,
    /// The number it keeps with `id`, as a pooled start's space does; the
    /// smallest free one otherwise.
    pub number: Option<SpaceNumber>,
    /// Leaves the worktree to the preparation, which creates it through
    /// [`crate::Spaces::create_pending_worktree`], so the record returns
    /// before Git runs. Otherwise the creation creates it as a preparation
    /// would.
    pub pending: bool,
    /// The commit that keeps the unsaved files the new branch starts with,
    /// as a copy another joined machine carried here does.
    pub files: Option<CommitId>,
}

impl Default for NewWorkspace<'_> {
    fn default() -> Self {
        Self {
            git_profile: None,
            path: None,
            options: CreationOptions::default(),
            parent: SpaceId::root(),
            converts: None,
            exact_branch: false,
            id: None,
            worktree: None,
            number: None,
            pending: false,
            files: None,
        }
    }
}

/// The chat a new workspace replaces, taking its ID, number, name and place
/// in the tree, which conversions records.
pub trait ReplacedChat: std::fmt::Debug + Send + Sync {
    /// The mode the workspace's agent starts in.
    fn mode(&self) -> &ModeName;

    /// `record` as the workspace that replaces the chat.
    fn workspace(&self, record: Workspace) -> Workspace;

    /// Record the replacement in the transaction that records the workspace.
    fn replace_chat(&self, tx: &Write<'_>) -> Result<()>;
}

pub(super) struct Configured {
    pub needs_setup: bool,
    /// The settings under which the worktree starts from the seed build.
    /// `None` for a worktree that takes no seed.
    pub seed: Option<crate::config::Effective>,
}

pub enum WorkspaceSource {
    New {
        base: Option<String>,
    },
    /// A restore opens it at its removal checkpoint and writes the unsaved
    /// files the checkpoint keeps into it.
    Existing {
        branch: crate::git::existing_branch::Branch,
        base: Option<String>,
        restores: Option<CheckpointNumber>,
    },
}

impl Spaces {
    /// Refuse `id` for a new workspace when a space, live or removed, has
    /// it.
    pub async fn refuse_taken_id(&self, id: &SpaceId) -> Result<()> {
        let live = self.find_space(id).await?.is_some();
        let removed = (self.removed_spaces().await?.iter()).any(|removed| removed.space_id == *id);
        ensure!(!live && !removed, "a space has the ID {id} already");
        Ok(())
    }

    pub async fn create_workspace_with(
        &self,
        daemon: &dyn Daemon,
        repository: impl Into<crate::repository::Selector>,
        name: String,
        base: Option<String>,
        new: NewWorkspace<'_>,
    ) -> Result<Workspace> {
        let (repo, git) = daemon
            .repositories()
            .lock_repository(repository.into())
            .await?;
        shoal_refs::check_branch_name(&name)?;
        let branch = self.available_branch(&repo, &name).await?;
        ensure!(
            !new.exact_branch || branch == name,
            "branch {name} conflicts with an existing branch or workspace; name another"
        );
        self.create_branch_workspace(
            daemon,
            &repo,
            name,
            branch,
            WorkspaceSource::New { base },
            new,
            git,
        )
        .await
    }

    /// Checks without creating anything. A missing branch is one the caller
    /// has yet to choose.
    pub async fn check_creation(
        &self,
        daemon: &dyn Daemon,
        repository: impl Into<crate::repository::Selector>,
        branch: Option<&str>,
        existing: Option<&str>,
        options: NewWorktreeOptions<'_>,
    ) -> Result<()> {
        let repo = daemon.repositories().repository(repository.into()).await?;
        daemon.repositories().ensure_available(&repo.id).await?;
        ensure_disposable_new(options.disposable, existing)?;
        let (name, opened) = match (branch, existing) {
            (Some(name), _) => {
                shoal_refs::check_branch_name(name)?;
                (Some(name.to_owned()), None)
            }
            (None, Some(selector)) => {
                match self.open_target(daemon, &repo, selector, options).await? {
                    branches::OpenTarget::Reopen(workspace) => {
                        return self
                            .check_reopen(
                                daemon,
                                &workspace,
                                workspace.branch().map(BranchName::as_str),
                            )
                            .await;
                    }
                    branches::OpenTarget::Create(branch) => {
                        (Some(branch.name.to_string()), Some(branch))
                    }
                }
            }
            (None, None) => (None, None),
        };
        if let Some(profile) = options.git_profile {
            self.config
                .current()
                .machine
                .git_profiles
                .profile(profile)?;
        }
        let named = match options.base {
            Some(base) => Some(self.named_base(&repo.id, base).await?),
            None => None,
        };
        // A base space's branch is read when the worktree is created.
        if let Some(NamedBase::Ref(base)) = named {
            let source = match (&name, &opened) {
                (_, Some(branch)) => BaseSource::Opened(branch),
                (Some(_), None) => BaseSource::New,
                (None, None) => BaseSource::Unsettled,
            };
            check_base(&repo, &base, source).await?;
        }
        self.check_new_workspace_path(daemon, &repo, name.as_deref(), options.path)
            .await
    }

    /// Runs under the repository's Git gate `git`, which settling releases.
    #[expect(
        clippy::too_many_arguments,
        reason = "what the workspace is created from and with, beside the daemon"
    )]
    pub async fn create_branch_workspace(
        &self,
        daemon: &dyn Daemon,
        repo: &crate::model::Repository,
        name: String,
        branch: BranchName,
        source: WorkspaceSource,
        new: NewWorkspace<'_>,
        git: gates::Gate,
    ) -> Result<Workspace> {
        let NewWorkspace {
            git_profile,
            path,
            options,
            parent,
            converts,
            exact_branch: _,
            id,
            worktree,
            number,
            pending,
            files,
        } = new;
        let existing = match &source {
            WorkspaceSource::Existing { restores: None, .. } => Some(branch.as_str()),
            WorkspaceSource::Existing {
                restores: Some(_), ..
            }
            | WorkspaceSource::New { .. } => None,
        };
        ensure_disposable_new(options.disposable, existing)?;
        if let Some(name) = git_profile {
            self.config.current().machine.git_profiles.profile(name)?;
        }
        let (source, base_space) = self.settle_base_space(&repo.id, source, pending).await?;
        let base_branch = match &source {
            WorkspaceSource::New { base, .. } | WorkspaceSource::Existing { base, .. } => {
                match base {
                    Some(base) => stack::base_branch(&repo.path, base).await?,
                    None => None,
                }
            }
        };
        let chosen = path.is_none();
        let path = self.new_workspace_path(daemon, repo, &name, path).await?;
        let name = match &options.name {
            Some(given) => given.checked()?,
            None => SpaceName::derive(&name, "workspace"),
        };
        let mut workspace = Workspace::record(
            id.unwrap_or_else(SpaceId::generate),
            repo.id.clone(),
            name,
            path,
            Head::Branch(branch),
            WorkspaceState::Preparing,
        );
        workspace.setup_skipped = options.skip_setup;
        workspace.disposable = options.disposable;
        if let Some(number) = number {
            workspace.number = number;
        }
        if let Some(worktree) = worktree {
            workspace.repository.worktree.id = worktree;
        }
        let mode = converts
            .as_ref()
            .map(|converting| converting.mode().clone());
        let placement = match converts {
            Some(converting) => Placement::Replacing(converting),
            None => Placement::Below(self.parent_link(daemon, parent).await?),
        };
        let record = Inserted {
            placement,
            chosen,
            pending: Some(PendingWorktree::of(
                (source, files, base_space),
                git_profile,
                mode,
            )),
        };
        let workspace = self
            .insert_workspace_as(workspace, base_branch, record)
            .await?;
        if pending {
            return self.workspace_by_id(&workspace.id).await;
        }
        self.create_recorded_worktree(daemon, repo, &workspace, git)
            .await
    }

    /// Releases the Git gate, starts a configured worktree from the seed
    /// build, then records how creation went. Once it went well, releases
    /// the carried commits its plan kept. Removal and setup wait for it to
    /// end.
    pub(super) async fn settle_creation(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        materialized: Result<Configured>,
        git: gates::Gate,
    ) -> Result<Workspace> {
        let creation = self.hold_creation(workspace, git).await?;
        let materialized = self
            .seed_worktree(daemon, repo, workspace, materialized)
            .await;
        let created = self.record_creation(workspace, materialized).await;
        if created.is_ok() {
            self.release_carried(daemon, &repo.id).await;
        }
        creation.release().await?;
        created
    }

    /// Replaces the repository's Git gate `git` with a claim on the
    /// workspace's creation, so other starts' Git operations need not wait
    /// for the seed clone while removal and setup still do.
    pub(super) async fn hold_creation(
        &self,
        workspace: &Workspace,
        git: gates::Gate,
    ) -> Result<Claim> {
        let wanted = Wanted::exclusive(ClaimKind::Creation, [&workspace.id]);
        let creation = self.claims.take(wanted).await?;
        drop(git);
        Ok(creation)
    }

    /// Returns whether setup is still needed.
    pub(super) async fn seed_worktree(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        materialized: Result<Configured>,
    ) -> Result<bool> {
        let configured = materialized?;
        if let Some(settings) = &configured.seed {
            daemon.seeds().apply_seed(repo, workspace, settings).await;
        }
        Ok(configured.needs_setup)
    }

    /// Ready, preparing while it needs setup, or failed.
    pub(super) async fn record_creation(
        &self,
        workspace: &Workspace,
        materialized: Result<bool>,
    ) -> Result<Workspace> {
        match materialized {
            Ok(needs_setup) => {
                self.finish_materialization(&workspace.id, needs_setup && !workspace.setup_skipped)
                    .await?
            }
            Err(error) => {
                (self.fail_creation(&workspace.id, format!("{error:#}"))).await?;
                let (name, number) = (&workspace.name, workspace.number);
                bail!(
                    "creating the worktree of {name} failed: {error:#}; `shoal setup {number}` retries it, and `shoal rm {number}` removes the workspace",
                    number = shoal_selectors::Selector::from(number)
                );
            }
        }
        self.workspace_by_id(&workspace.id).await
    }

    /// Stacks the workspace on the workspace that owns `base_branch`.
    /// `pending` is the worktree it is still to get, or none for a worktree
    /// it adopts. Refuses a parent chat being removed, which takes no new
    /// workspace, and, when `chosen`, a directory Shoal chose whose name
    /// another workspace took meanwhile. Returns the record with the number
    /// it took.
    pub(super) async fn insert_workspace(
        &self,
        record: Workspace,
        base_branch: Option<BranchName>,
        parent: tree::Parent,
        pending: Option<PendingWorktree>,
        chosen: bool,
    ) -> Result<Workspace> {
        let inserted = Inserted {
            placement: Placement::Below(parent),
            chosen,
            pending,
        };
        self.insert_workspace_as(record, base_branch, inserted)
            .await
    }

    /// Records `record` in the CI job's task space whose ID it takes, which
    /// keeps its number, name and parent and becomes the job's workspace.
    /// `pending` is the worktree it is still to get.
    pub(super) async fn insert_in_task(
        &self,
        record: Workspace,
        pending: PendingWorktree,
    ) -> Result<Workspace> {
        let inserted = Inserted {
            placement: Placement::TakingTask,
            chosen: true,
            pending: Some(pending),
        };
        self.insert_workspace_as(record, None, inserted).await
    }

    /// `inserted` says whether it goes below a parent, in place of the chat
    /// it converts or in the task space it takes.
    async fn insert_workspace_as(
        &self,
        record: Workspace,
        base_branch: Option<BranchName>,
        Inserted {
            placement,
            chosen,
            pending,
        }: Inserted,
    ) -> Result<Workspace> {
        let record = match &placement {
            Placement::Replacing(converting) => converting.workspace(record),
            Placement::Below(_) | Placement::TakingTask => record,
        };
        ensure!(
            pending.is_some() == record.checkout.is_pending(),
            "a workspace records the plan of its worktree exactly while it is pending"
        );
        let marker = match record.checkout.git_dir().map(std::path::Path::to_owned) {
            Some(git_dir) => {
                off_runtime::run(move || shoal_daemon_base::ownership::marked_owner(&git_dir))
                    .await?
            }
            None => None,
        };
        let held = [self.space_removals.clone(), self.completed_owners.clone()];
        let records = self.records.clone();
        self.store
            .write(move |tx| {
                let replaced = match &placement {
                    Placement::Replacing(_) => Some(&record.id),
                    Placement::Below(_) | Placement::TakingTask => None,
                };
                availability::ensure_branch_available(
                    &tx.state(),
                    record.repository_id(),
                    record.branch().map(BranchName::as_str),
                    replaced,
                )?;
                store::ensure_path_unrecorded(&tx.state(), &record.path)?;
                if chosen {
                    availability::ensure_directory_free(&tx.state(), &record.path)?;
                }
                let destinations = records.repositories().move_destinations(&tx.state())?;
                availability::ensure_path_outside_moves(&destinations, &record.path)?;
                let workspaces = shoal_store::spaces::workspaces_among(&tx.state(), None)?;
                for workspace in workspaces {
                    let claimed = record.checkout.git_dir().is_some_and(|git_dir| {
                        claims_git_dir(&workspace, git_dir, marker.as_deref())
                    });
                    ensure!(
                        !claimed,
                        "Git worktree is already owned by {}; restore its recorded path",
                        workspace.name
                    );
                }
                let base_worktree = match &base_branch {
                    Some(branch) => stack::base_on(&tx.state(), record.repository_id(), branch),
                    None => None,
                };
                // Recorded first, so the workspace's creation names it.
                if let Placement::Below(parent) = &placement {
                    tree::place_opened(
                        tx,
                        Some(record.repository_id()),
                        &record.id,
                        parent,
                        &held,
                    )?;
                }
                let mut record = record;
                worktree_row::record_worktree(
                    tx,
                    &mut record,
                    base_worktree.as_ref(),
                    pending.as_ref(),
                )?;
                // Named first, so a conversion's event names the worktree. A
                // new space's record names it from the start.
                spaces::records::work_in(tx, &record.id, Some(&record.repository.worktree.id));
                let number = match &placement {
                    Placement::Replacing(converting) => {
                        converting.replace_chat(tx)?;
                        record.number
                    }
                    Placement::TakingTask => crate::tasks::take_for_workspace(tx, &record.id)?,
                    Placement::Below(_) => spaces::records::record(
                        tx,
                        &*records,
                        &spaces::records::NewSpace {
                            id: &record.id,
                            repository_id: Some(record.repository_id()),
                            name: &record.name,
                            number: record.number,
                            mode: record.mode.as_ref(),
                            narrowing: &record.narrowing,
                            created_at: crate::time::UnixTime::now(),
                            root_dir: None,
                            worktree: Some(&record.repository.worktree.id),
                            disposable: record.disposable,
                            hidden: false,
                        },
                    )?,
                };
                records
                    .repositories()
                    .touch_repository(tx, record.repository_id())?;
                record.parent = tree::parent(&tx.read(), &record.id)?;
                Ok(Workspace { number, ..record })
            })
            .await
    }

    /// A restore's `files` go in before the workspace can be used.
    pub(super) async fn materialize_worktree(
        &self,
        daemon: &dyn Daemon,
        repo: &crate::model::Repository,
        workspace: &Workspace,
        source: WorkspaceSource,
        files: Option<&checkpoints::RestoredFiles>,
        git_profile: Option<&str>,
    ) -> Result<Configured> {
        if let WorkspaceSource::Existing { branch, .. } = &source {
            self.materialize_branch(repo, branch).await?;
        }
        let base = self.resolve_worktree_base(repo, workspace, &source).await?;
        let commit = self.record_worktree_base(repo, workspace, &base).await?;
        let new_branch = matches!(&source, WorkspaceSource::New { .. })
            && creates_branch(repo, workspace).await?;
        git::worktree::add(
            &repo.path,
            &workspace.path,
            workspace.require_branch("creating a branch worktree")?,
            new_branch.then_some(commit.as_str()),
        )
        .await?;
        self.configure_worktree(daemon, workspace, files, git_profile)
            .await
    }

    /// Records the worktree's identity, writes a restore's files into it,
    /// then applies its Git profile. Settling does the seed build.
    pub(super) async fn configure_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        files: Option<&checkpoints::RestoredFiles>,
        git_profile: Option<&str>,
    ) -> Result<Configured> {
        self.record_worktree_identity(workspace).await?;
        if let Some(files) = files {
            checkpoints::write_files(&workspace.path, files).await?;
        }
        let config = self.config.current();
        let settings = daemon
            .settings()
            .workspace_settings_from(&config, workspace)
            .await?;
        self.apply_workspace_git_profile(workspace, &config, &settings, git_profile)
            .await?;
        Ok(Configured {
            needs_setup: settings.setup.command.is_some()
                || settings.hooks.pre_setup.is_some()
                || settings.setup.copy_ignored,
            seed: Some(settings),
        })
    }

    async fn resolve_worktree_base(
        &self,
        repo: &Repository,
        workspace: &Workspace,
        source: &WorkspaceSource,
    ) -> Result<String> {
        match source {
            WorkspaceSource::Existing { base, .. } => {
                self.existing_branch_base(
                    repo,
                    workspace.require_branch("opening a branch")?,
                    base.as_deref(),
                )
                .await
            }
            WorkspaceSource::New { base, .. } => self.new_branch_base(repo, base.as_deref()).await,
        }
    }

    async fn existing_branch_base(
        &self,
        repo: &Repository,
        branch: &BranchName,
        base: Option<&str>,
    ) -> Result<String> {
        match base {
            Some(base) => Ok(base.to_owned()),
            None => existing_base(repo, branch).await,
        }
    }

    /// The local default branch as the background sync left it, or a named
    /// base, fetching a remote branch it names.
    pub(super) async fn new_branch_base(
        &self,
        repo: &Repository,
        base: Option<&str>,
    ) -> Result<String> {
        let Some(base) = base else {
            let default =
                crate::git::default_branch::resolve(&repo.path, DefaultBranchLookup::Discover)
                    .await?;
            return Ok(git::local_ref(&default));
        };
        let remotes = git::remote_names(&repo.path).await?;
        // An explicit ref stays an escape hatch when remote default-branch
        // discovery is unavailable. Only a remote branch it names is
        // fetched.
        let lookup = DefaultBranchLookup::Cached;
        if let Ok(default) =
            crate::git::default_branch::locate_among(&repo.path, &remotes, lookup).await
        {
            let default_ref = git::local_ref(&default.name);
            if default.name == base || default_ref == base {
                return Ok(default_ref);
            }
        }
        if let Some((remote, branch)) = git::remote_branch_among(&repo.path, base, &remotes).await?
        {
            return git::fetch::configured_branch(&repo.path, &remote, &branch)
                .await
                .with_context(|| {
                    format!("could not fetch {remote}/{branch} before creating workspace; pass a commit to start from the local state")
                });
        }
        Ok(base.to_owned())
    }

    /// Records the base before Git creates the worktree.
    pub(super) async fn record_worktree_base(
        &self,
        repo: &Repository,
        workspace: &Workspace,
        base: &str,
    ) -> Result<String> {
        let (commit, reference) = recorded_base(repo, base).await?;
        let (id, recorded_commit) = (workspace.id.clone(), commit.clone());
        (self.store)
            .write(move |db| {
                let base = StoredBase {
                    commit: recorded_commit.into(),
                    reference,
                };
                write_base(db, &id, base)
            })
            .await?;
        Ok(commit)
    }

    async fn apply_workspace_git_profile(
        &self,
        workspace: &Workspace,
        config: &Config,
        settings: &crate::config::Effective,
        git_profile: Option<&str>,
    ) -> Result<()> {
        if let Some(name) = git_profile.or(settings.git_profile.as_deref()) {
            crate::git::profile::apply(&workspace.path, config.machine.git_profiles.profile(name)?)
                .await
                .with_context(|| format!("apply git profile {name}"))?;
        }
        Ok(())
    }

    /// Refuses a workspace another operation, such as a removal, took
    /// while its worktree was created.
    async fn finish_materialization(&self, id: &SpaceId, needs_setup: bool) -> Result<()> {
        let id = id.to_owned();
        let state = if needs_setup {
            WorkspaceState::Preparing
        } else {
            WorkspaceState::Ready
        };
        self.store
            .write(move |db| {
                let preparing = [WorkspaceState::Preparing];
                match crate::workspace::lifecycle::move_space_to(db, &id, &preparing, state, None)?
                {
                    Transition::Moved => {}
                    Transition::Stale(current) => bail!("workspace is {current}"),
                    Transition::Gone => bail!("workspace no longer exists"),
                }
                let mut created = Ok(());
                crate::spaces::records::update_workspace(db, &id, |row| {
                    row.setup_finished = !needs_setup && !row.setup_skipped;
                    created = row.created();
                });
                pending::rows::forget(db, &id);
                created
            })
            .await
    }

    /// Fail the workspace `id`, whose worktree was not made, with `error`,
    /// as [`Self::fail_preparation`] does. A conversion into it records in
    /// the same transaction that it gives the chat back, so a retry that
    /// takes the workspace once the creation lets go of it takes over from
    /// that undo.
    async fn fail_creation(&self, id: &SpaceId, error: String) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |tx| {
                let from = [WorkspaceState::Preparing, WorkspaceState::Failed];
                let failed = WorkspaceState::Failed;
                let moved = crate::workspace::lifecycle::move_space_to(
                    tx,
                    &id,
                    &from,
                    failed,
                    Some(&error),
                )?;
                if moved == Transition::Moved {
                    let failed = crate::conversions::decide::Event::WorktreeFailed;
                    crate::conversions::pending::change(tx, &id, &failed)?;
                }
                Ok(())
            })
            .await
    }

    /// Fail the workspace `id` with `error` while its preparation, or the
    /// setup that just failed, holds it. One another operation took
    /// meanwhile, such as a removal, is that operation's.
    pub async fn fail_preparation(&self, id: &SpaceId, error: String) -> Result<()> {
        let from = [WorkspaceState::Preparing, WorkspaceState::Failed];
        let failed = self.move_state(id, &from, WorkspaceState::Failed, Some(error));
        match failed.await? {
            Transition::Moved | Transition::Stale(_) | Transition::Gone => Ok(()),
        }
    }
}

struct Inserted {
    placement: Placement,
    chosen: bool,
    pending: Option<PendingWorktree>,
}

enum Placement {
    Below(tree::Parent),
    Replacing(Box<dyn ReplacedChat>),
    /// In the CI job's task space whose ID the workspace takes.
    TakingTask,
}

/// Its removal would delete a branch the user had before. A restore's
/// branch counts as new: a disposable restore reserves a name no branch
/// has, which its worktree's creation makes.
fn ensure_disposable_new(disposable: bool, existing: Option<&str>) -> Result<()> {
    match (disposable, existing) {
        (true, Some(branch)) => {
            bail!("--disposable applies only to a new branch; {branch} already exists")
        }
        _ => Ok(()),
    }
}

/// True when the workspace has a branch that no earlier, cut-short try
/// created. The record reserved its name, which no branch had then.
pub(super) async fn creates_branch(repo: &Repository, workspace: &Workspace) -> Result<bool> {
    match workspace.branch() {
        Some(branch) => Ok(!git::ref_exists(&repo.path, &git::local_ref(branch)).await?),
        None => Ok(false),
    }
}

/// As [`creates_branch`] says, but refuses a branch an earlier try created
/// at another commit, which the copied files would not fit.
pub(super) async fn creates_branch_at(
    repo: &Repository,
    workspace: &Workspace,
    head: &str,
) -> Result<bool> {
    let creates = creates_branch(repo, workspace).await?;
    if let (false, Some(branch)) = (creates, workspace.branch()) {
        let tip =
            git::resolve_commit(&repo.path, &git::local_ref(branch), git::run_isolated).await?;
        ensure!(
            tip.as_str() == head,
            "branch {branch}, which an earlier try created at {tip}, no longer starts where the copy does, at {head}; delete it with `git branch -D {branch}`, then try again"
        );
    }
    Ok(creates)
}

/// Record `base` as the base of the workspace `id`.
pub(super) fn write_base(db: &Write<'_>, id: &SpaceId, base: StoredBase) -> Result<()> {
    let before = crate::spaces::records::base_ref(db, id);
    crate::spaces::records::update_workspace(db, id, |row| row.set_base(base));
    crate::spaces::records::journal_base_ref(db, id, before)
}

/// The commit and full ref name `shoal diff` records for a workspace base.
/// A base that names no ref, such as a commit, records no ref.
pub(super) async fn recorded_base(
    repo: &crate::model::Repository,
    base: &str,
) -> Result<(String, Option<String>)> {
    let (commit, reference) =
        git::resolve_named_commit(&repo.path, base, git::run_isolated).await?;
    Ok((
        commit.into(),
        reference.starts_with("refs/").then_some(reference),
    ))
}

enum BaseSource<'a> {
    New,
    Opened(&'a git::existing_branch::Branch),
    /// Not chosen yet: either may follow, and the settled request is checked
    /// again.
    Unsettled,
}

/// Opening a remote branch fetches and creates it before resolving the
/// base, which may name it in any form, so only creation can check that
/// base.
async fn check_base(
    repo: &crate::model::Repository,
    base: &str,
    source: BaseSource<'_>,
) -> Result<()> {
    match source {
        BaseSource::New => check_new_branch_base(repo, base).await,
        BaseSource::Opened(branch) if branch.remote.is_some() => Ok(()),
        BaseSource::Opened(_) => check_local_base(repo, base).await,
        BaseSource::Unsettled => match check_local_base(repo, base).await {
            Ok(()) => Ok(()),
            Err(_) => check_new_branch_base(repo, base).await,
        },
    }
}

/// A new branch first fetches a remote branch base, which the remote must
/// have. Any other base must resolve here.
async fn check_new_branch_base(repo: &crate::model::Repository, base: &str) -> Result<()> {
    if let Some((remote, branch)) = git::remote_branch(&repo.path, base).await? {
        ensure!(
            git::remote_has_branch(&repo.path, &remote, &branch).await?,
            "base {base} is not a branch on {remote}"
        );
        return Ok(());
    }
    check_local_base(repo, base).await
}

/// An opened local branch uses its base without fetching.
async fn check_local_base(repo: &crate::model::Repository, base: &str) -> Result<()> {
    git::resolve_commit(&repo.path, base, git::run_isolated)
        .await
        .with_context(|| format!("base {base} is not a commit"))?;
    Ok(())
}

/// A live local default ref, or the commit the worktree opened at.
pub async fn existing_base(repo: &crate::model::Repository, branch: &BranchName) -> Result<String> {
    if let Ok(name) =
        crate::git::default_branch::resolve(&repo.path, DefaultBranchLookup::Cached).await
    {
        let default = git::local_ref(&name);
        if name != *branch && git::ref_exists(&repo.path, &default).await? {
            return Ok(default);
        }
    }
    Ok(
        git::verify_revision(&repo.path, &git::local_ref(branch), git::run_isolated)
            .await?
            .trim()
            .to_owned(),
    )
}

pub(crate) mod pending;
mod worktree_row;

pub(super) use pending::restored_checkpoint;

#[cfg(test)]
mod tests;
