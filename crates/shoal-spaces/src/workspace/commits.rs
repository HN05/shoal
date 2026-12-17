//! Workspaces at a commit: worktrees at a detached HEAD with no branch of
//! their own. See `docs/design/spaces.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::forge::numbers::PullNumber;
use anyhow::{Context, Result};
use shoal_daemon_base::workspace_heads::current_head;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_refs::{BranchName, CommitId};
use std::path::PathBuf;

use shoal_store::workspace_records::{StoredBase, StoredHead};

use super::super::workspace::{
    NewWorkspace,
    checkpoints::RestoredFiles,
    creation::{Configured, PendingWorktree, RecordedWorkspace, WorktreePlan},
};
use crate::{
    git,
    model::{
        Base, Checkout, Head, MadeFor, OpenedWorkspace, Repository, StartingCommit, Workspace,
    },
    protocol::{CommitStart, CreationOptions, PullHead},
    scope::Caller,
    state::WorkspaceState,
};
use shoal_daemon_base::gates;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::space_names::SpaceSelector;

pub(super) struct Start {
    pub(super) at: StartingCommit,
    directory: String,
    name: SpaceName,
    /// None compares with `at`.
    diff_ref: Option<String>,
}

/// Recorded before its worktree is checked out at the job's commit.
pub struct RecordedJobWorkspace {
    repo: Repository,
    workspace: RecordedWorkspace,
    git: gates::Gate,
}

impl RecordedJobWorkspace {
    pub fn id(&self) -> &SpaceId {
        &self.workspace.workspace.id
    }
}

/// New IDs for the space and its worktree unless a restore keeps their
/// own.
pub struct NewRecord {
    pub id: Option<SpaceId>,
    pub worktree: Option<WorktreeId>,
    pub place: NewPlace,
}

/// The space the worktree is for.
#[derive(Debug)]
pub enum NewPlace {
    /// A new space, below the space with this ID.
    Below(SpaceId),
    /// The space that holds it without working there, as
    /// [`super::NewWorkspace::held_by`] says.
    HeldBy(super::creation::Holder),
    /// The chat that becomes the workspace, as
    /// [`super::NewWorkspace::converts`] says.
    Replacing(Box<dyn super::creation::ReplacedChat>),
}

impl NewPlace {
    /// The parent, holder and replaced chat a new workspace takes.
    pub(crate) fn into_parts(
        self,
    ) -> (
        SpaceId,
        Option<super::creation::Holder>,
        Option<Box<dyn super::creation::ReplacedChat>>,
    ) {
        match self {
            Self::Below(parent) => (parent, None, None),
            Self::HeldBy(holder) => (SpaceId::root(), Some(holder), None),
            Self::Replacing(chat) => (SpaceId::root(), None, Some(chat)),
        }
    }
}

impl Spaces {
    /// The priority is at most the caller's own. Setup runs as for any workspace unless
    /// the caller skips it.
    pub async fn create_commit_workspace(
        &self,
        daemon: &dyn Daemon,
        repository: crate::repository::Selector,
        (parent, caller): (SpaceId, &Caller),
        start: CommitStart,
        options: CreationOptions,
    ) -> Result<Workspace> {
        let priority = self
            .given_priority(daemon, caller, options.priority)
            .await?;
        let new = NewWorkspace {
            options,
            parent,
            ..Default::default()
        };
        let workspace = self
            .create_at_commit_start(daemon, repository, start, new)
            .await?;
        self.give_priority(&workspace.id, priority).await?;
        Ok(workspace)
    }

    /// A pending `new` waits for its preparation to create its worktree.
    pub(crate) async fn create_at_commit_start(
        &self,
        daemon: &dyn Daemon,
        repository: crate::repository::Selector,
        start: CommitStart,
        new: NewWorkspace<'_>,
    ) -> Result<Workspace> {
        if let CommitStart::Copy(source) = start {
            return (self.create_copy(daemon, repository, &source, super::CopyPlace::Commit, new))
                .await;
        }
        // Check before resolving the start, which may fetch: a scoped
        // process reaches only its own repository.
        self.ensure_parent_repository(daemon, &repository, &new.parent)
            .await?;
        let (repo, git) = daemon.repositories().lock_repository(repository).await?;
        self.create_at_start(daemon, &repo, start, new, git).await
    }

    /// Reuses the workspace made for or linked to the PR, moved to `head`
    /// when the PR's head moved unless it is a branch workspace, so there is
    /// at most one per PR. A scoped
    /// `caller` takes over no workspace outside its scope.
    pub async fn open_pull_head(
        &self,
        daemon: &dyn Daemon,
        repository: crate::repository::Selector,
        url: crate::forge::items::reference::ItemRef,
        head: PullHead,
        new: NewWorkspace<'_>,
        caller: &Caller,
    ) -> Result<OpenedWorkspace> {
        self.ensure_parent_repository(daemon, &repository, &new.parent)
            .await?;
        let (repo, git) = daemon.repositories().lock_repository(repository).await?;
        if let Some(workspace) = self.pull_workspace(&repo.id, &url, head.number).await? {
            (self.ensure_takes_over(daemon, &workspace, caller)).await?;
            // A branch workspace pushes to the PR's head, which it keeps.
            match workspace.branch() {
                Some(branch) => {
                    // Writes refs through the worktree only once it is the
                    // workspace's own, on its recorded branch.
                    self.reopen_owned_workspace(daemon, &workspace, Some(branch.as_str()))
                        .await?;
                    record_fork_head(&repo, &workspace.path, branch, &head).await?
                }
                None => {
                    self.move_to_pull_head(daemon, &repo, &workspace, &head)
                        .await?;
                    if let Some(base) = head.base {
                        self.record_diff_ref(&workspace.id, base).await?;
                    }
                }
            }
            // Its last opener owns it, as a reopened branch's does. A
            // workspace's child stays its parent's.
            let workspace = match workspace.parent {
                Some(parent) if parent.worktree.is_some() => {
                    self.workspace_by_id(&workspace.id).await?
                }
                _ => {
                    self.give_to_parent(daemon, &SpaceSelector::id(&workspace.id), new.parent)
                        .await?
                }
            };
            return Ok(OpenedWorkspace {
                workspace,
                reused: true,
            });
        }
        let start = CommitStart::PullHead(head);
        Ok(OpenedWorkspace {
            workspace: (self.create_at_start(daemon, &repo, start, new, git)).await?,
            reused: false,
        })
    }

    /// Runs under the Git gate `git`. A pending workspace's worktree waits in
    /// its record for its preparation.
    async fn create_at_start(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        start: CommitStart,
        NewWorkspace {
            parent,
            options,
            pending,
            ..
        }: NewWorkspace<'_>,
        git: gates::Gate,
    ) -> Result<Workspace> {
        // Recorded with its parent, so one whose creation fails is still
        // there.
        let start = self.resolve_start(repo, start).await?;
        let head = start.at.commit.clone();
        let name = match &options.name {
            Some(given) => given.checked()?,
            None => start.name,
        };
        let new = NewRecord {
            id: None,
            worktree: None,
            place: NewPlace::Below(parent),
        };
        let workspace = self
            .record_commit_workspace(
                daemon,
                repo,
                (&start.directory, name),
                (start.at, start.diff_ref),
                (
                    new,
                    WorktreePlan::pending(PendingWorktree::commit(head), pending),
                ),
                options,
            )
            .await?;
        if pending {
            return self.workspace_by_id(&workspace.workspace.id).await;
        }
        self.create_recorded_worktree(daemon, repo, workspace, git)
            .await
    }

    /// Fetches `commit` under `reference` from `origin`, else by itself.
    /// The workspace takes the job's own space `space`, which waited as
    /// its task space, keeping its ID, number and name, below the system
    /// space as the machine's own work. It is made for nothing, so no PR
    /// reuses it, and is disposable, without setup.
    /// [`Self::check_out_job_workspace`] creates its worktree. A workspace
    /// an earlier claim recorded in `space` before a crash cut it off, which
    /// is still pending, is taken again, so the claim can be repeated.
    pub async fn record_job_workspace(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        repository_id: &RepositoryId,
        directory: &str,
        (commit, reference): (&CommitId, Option<&str>),
    ) -> Result<RecordedJobWorkspace> {
        let (repo, git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(repository_id))
            .await?;
        fetch_job_commit(&repo, commit, reference).await?;
        if let Some(workspace) = self.pending_job_workspace(space, &repo.id).await {
            let workspace = self.claim_pending_worktree(&workspace).await?;
            return Ok(RecordedJobWorkspace {
                repo,
                workspace,
                git,
            });
        }
        let path = self
            .new_workspace_path(daemon, &repo, directory, None)
            .await?;
        let name = crate::spaces::space_name(&self.store.state(), space)
            .with_context(|| format!("the job's space {space} is gone"))?;
        let workspace = job_workspace((space, name), &repo.id, path, commit);
        let pending = PendingWorktree::commit(commit.to_owned());
        let workspace = self.insert_in_task(workspace, pending).await?;
        Ok(RecordedJobWorkspace {
            repo,
            workspace,
            git,
        })
    }

    /// The workspace of `repository` in the job's space `space` whose
    /// worktree is still pending, if any.
    async fn pending_job_workspace(
        &self,
        space: &SpaceId,
        repository: &RepositoryId,
    ) -> Option<Workspace> {
        let workspace = self.workspace_by_id(space).await.ok()?;
        let pending = workspace.checkout.is_pending() && workspace.repository_id() == repository;
        pending.then_some(workspace)
    }

    /// The seed clone still happens. One that fails stays `failed`.
    pub async fn check_out_job_workspace(
        &self,
        daemon: &dyn Daemon,
        recorded: RecordedJobWorkspace,
    ) -> Result<Workspace> {
        let RecordedJobWorkspace {
            repo,
            workspace,
            git,
        } = recorded;
        self.create_recorded_worktree(daemon, &repo, workspace, git)
            .await
    }

    /// The repository's workspace for a fork's PR: the one at a commit
    /// made for or linked to it, or the branch workspace that pushes to its
    /// head, as `shoal branch create --head` leaves one.
    pub async fn pull_workspace(
        &self,
        repository_id: &RepositoryId,
        url: &crate::forge::items::reference::ItemRef,
        number: PullNumber,
    ) -> Result<Option<Workspace>> {
        let made_for = Some(MadeFor::Pr(number));
        for workspace in self.list_workspaces().await? {
            if workspace.repository_id() != repository_id {
                continue;
            }
            let linked = workspace.links.prs.iter().any(|pr| pr.url == *url);
            let found = match workspace.at() {
                Some(at) => at.made_for == made_for || linked,
                // A branch Git cannot read takes no PR's head.
                None => {
                    workspace.assigned_base_pull() == Some(number)
                        && git::fork_head::pull_pushed_to(&workspace)
                            .await
                            .ok()
                            .flatten()
                            == Some(number)
                }
            };
            if found {
                return Ok(Some(workspace));
            }
        }
        Ok(None)
    }

    /// The caller holds the Git gate. Does nothing when the workspace is
    /// there already. The lifecycle reservation excludes removal, restores
    /// and new commands meanwhile.
    async fn move_to_pull_head(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        head: &PullHead,
    ) -> Result<()> {
        // Reopening is activity, which restarts its idle cleanup timers.
        self.reopen_owned_workspace(daemon, workspace, None).await?;
        let at = workspace
            .at()
            .context("workspace records no starting commit")?;
        if at.commit == head.commit {
            return Ok(());
        }
        let reserved = self
            .reserve_lifecycle(&workspace.id, WorkspaceState::Updating)
            .await?;
        let result = self
            .replace_pull_head(repo, workspace, at.commit.as_str(), head)
            .await;
        (self.release_lifecycle(reserved, workspace.error.clone())).await?;
        result
    }

    /// Refuses a workspace running commands, or with commits or changes of
    /// its own, as a branch workspace that diverged from its PR is refused.
    async fn replace_pull_head(
        &self,
        repo: &Repository,
        workspace: &Workspace,
        start: &str,
        head: &PullHead,
    ) -> Result<()> {
        anyhow::ensure!(
            !self.workspace_has_executions(&workspace.id).await?,
            "workspace {} runs commands; stop them before {}'s new head replaces its checkout",
            workspace.name,
            head.number.selector()
        );
        let current = current_head(workspace).await?;
        anyhow::ensure!(
            current == start && git::status::porcelain(&workspace.path).await?.is_empty(),
            "workspace {} has commits or changes of its own since {}'s earlier head; remove it to open the PR's new head",
            workspace.name,
            head.number.selector()
        );
        let fetched = pull_head(repo, head).await?;
        self.move_to_start(workspace, fetched.at.commit).await
    }

    /// Runs before the job's first step. Fetches from `origin` under
    /// `reference` when given. Does nothing when the checkout is there
    /// already. The lifecycle reservation excludes removal meanwhile.
    pub async fn move_job_workspace(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        commit: &CommitId,
        reference: Option<&str>,
    ) -> Result<()> {
        let workspace = self.workspace_by_id(id).await?;
        let (repo, _guard) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        let reserved = self
            .reserve_lifecycle(&workspace.id, WorkspaceState::Updating)
            .await?;
        let result = self
            .move_reserved_job_workspace(daemon, &repo, &workspace, commit, reference)
            .await;
        (self.release_lifecycle(reserved, workspace.error.clone())).await?;
        result
    }

    /// Requires the worktree proven as the workspace's own.
    async fn move_reserved_job_workspace(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        commit: &CommitId,
        reference: Option<&str>,
    ) -> Result<()> {
        self.verify_worktree(daemon, workspace).await?;
        if current_head(workspace).await? == *commit {
            return Ok(());
        }
        fetch_job_commit(repo, commit, reference).await?;
        self.move_to_start(workspace, commit.to_owned()).await
    }

    /// The caller holds the repository's Git gate.
    pub(super) async fn move_to_start(
        &self,
        workspace: &Workspace,
        commit: CommitId,
    ) -> Result<()> {
        git::detached::move_to(&workspace.path, commit.as_str()).await?;
        self.record_starting_commit(&workspace.id, commit).await
    }

    /// The diff compares with it too.
    pub(super) async fn record_starting_commit(
        &self,
        id: &SpaceId,
        commit: CommitId,
    ) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |db| {
                crate::spaces::records::update_workspace(db, &id, |row| {
                    if let StoredHead::Commit { commit: start, .. } = &mut row.head {
                        *start = commit.clone();
                    }
                    let reference = row.base().and_then(|base| base.reference.clone());
                    row.set_base(StoredBase { commit, reference });
                });
                Ok(())
            })
            .await
    }

    /// Such as the base branch a PR now targets.
    async fn record_diff_ref(&self, id: &SpaceId, reference: String) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |db| {
                let before = crate::spaces::records::base_ref(db, &id);
                crate::spaces::records::update_workspace(db, &id, |row| {
                    if let Some(base) = row.base_mut() {
                        base.reference = Some(reference);
                    }
                });
                crate::spaces::records::journal_base_ref(db, &id, before)
            })
            .await
    }

    /// Without a branch, at the removed HEAD with the unsaved files its
    /// checkpoint keeps. It keeps the commit it started `at`.
    pub(crate) async fn restore_commit_workspace(
        &self,
        daemon: &dyn Daemon,
        kept: crate::restore::worktree::Kept<'_>,
        new: NewRecord,
        at: StartingCommit,
    ) -> Result<Workspace> {
        let (repo, git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(kept.repository))
            .await?;
        let base = kept.worktree.base.as_ref();
        let diff_ref = base.and_then(|base| base.reference.as_deref());
        let diff_ref = surviving_ref(&repo, diff_ref).await?;
        // Its directory comes from where it started, never its name.
        let directory = at.directory_seed();
        let held = matches!(new.place, NewPlace::HeldBy(_));
        let plan = PendingWorktree::restore(kept.worktree.checkpoint.number);
        let workspace = self
            .record_commit_workspace(
                daemon,
                &repo,
                (&directory, kept.name.clone()),
                (at, diff_ref),
                (new, WorktreePlan::Create(plan)),
                CreationOptions {
                    skip_setup: kept.worktree.setup_skipped || held,
                    disposable: kept.disposable,
                    ..Default::default()
                },
            )
            .await?;
        self.create_recorded_worktree(daemon, &repo, workspace, git)
            .await
    }

    /// The diff compares with `diff_ref`, else with `at`. The caller holds
    /// the repository's Git gate.
    async fn record_commit_workspace(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        (directory, name): (&str, SpaceName),
        (at, diff_ref): (StartingCommit, Option<String>),
        (new, plan): (NewRecord, WorktreePlan),
        options: CreationOptions,
    ) -> Result<RecordedWorkspace> {
        let path = self
            .new_workspace_path(daemon, repo, directory, None)
            .await?;
        let holder = match &new.place {
            NewPlace::HeldBy(holder) => Some(holder.space.clone()),
            NewPlace::Below(_) | NewPlace::Replacing(_) => None,
        };
        let id = holder.or(new.id).unwrap_or_else(SpaceId::generate);
        let state = WorkspaceState::Preparing;
        let base = Base {
            commit: at.commit.clone(),
            reference: diff_ref,
        };
        let head = Head::Commit(at);
        let mut workspace = Workspace::record(id, repo.id.clone(), name, path, head, state);
        if let Some(worktree) = new.worktree {
            workspace.repository.worktree.id = worktree;
        }
        workspace.checkout = Checkout::Pending {
            base: Some(base),
            git_dir: None,
        };
        workspace.setup_skipped = options.skip_setup;
        workspace.disposable = options.disposable;
        match new.place {
            NewPlace::HeldBy(holder) => self.insert_held(workspace, plan, holder.access).await,
            NewPlace::Replacing(chat) => self.insert_replacing(workspace, plan, chat).await,
            NewPlace::Below(parent) => {
                let parent = self.parent_link(daemon, parent).await?;
                (self.insert_workspace(workspace, None, parent, plan, true)).await
            }
        }
    }

    /// Writes a restore's `files` into the worktree.
    pub(super) async fn materialize_commit_worktree(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        head: &CommitId,
        files: Option<&RestoredFiles>,
    ) -> Result<Configured> {
        git::detached::add_workspace(&repo.path, &workspace.path, head.as_str()).await?;
        self.configure_worktree(daemon, workspace, files, None)
            .await
    }

    async fn resolve_start(&self, repo: &Repository, start: CommitStart) -> Result<Start> {
        match start {
            CommitStart::Revision(base) => {
                let base = self.commit_base(&repo.id, base).await?;
                self.resolve_revision(repo, base.as_deref()).await
            }
            CommitStart::PullHead(head) => pull_head(repo, &head).await,
            CommitStart::Copy(_) => anyhow::bail!("a copy starts from its source's HEAD"),
        }
    }

    /// Resolves as a branch workspace's `--base` does, fetching a remote
    /// branch it names. A tag or commit that does not resolve makes `origin`
    /// fetch with its tags once before trying again.
    pub(super) async fn resolve_revision(
        &self,
        repo: &Repository,
        base: Option<&str>,
    ) -> Result<Start> {
        let revision = self.new_branch_base(repo, base).await?;
        let resolve = || git::resolve_named_commit(&repo.path, &revision, git::run_isolated);
        let (commit, reference) = match resolve().await {
            Ok(resolved) => resolved,
            Err(error) => {
                if git::fetch::with_tags(&repo.path, "origin").await.is_err() {
                    return Err(error.context(format!("{revision} is not a commit here")));
                }
                (resolve().await)
                    .with_context(|| format!("{revision} is not a commit here or on origin"))?
            }
        };
        Ok(named_start(commit, base, &reference))
    }
}

/// A deleted ref, such as a merged PR's base branch, leaves the diff
/// comparing with the starting commit.
async fn surviving_ref(repo: &Repository, reference: Option<&str>) -> Result<Option<String>> {
    let Some(reference) = reference else {
        return Ok(None);
    };
    Ok(git::ref_exists(&repo.path, reference)
        .await?
        .then(|| reference.to_owned()))
}

/// Fetches with `reference`, which may have moved past `commit` since, and
/// else by itself.
async fn fetch_job_commit(
    repo: &Repository,
    commit: &CommitId,
    reference: Option<&str>,
) -> Result<()> {
    let present = async || {
        git::resolve_commit(
            &repo.path,
            &format!("{commit}^{{commit}}"),
            git::run_isolated,
        )
        .await
        .is_ok()
    };
    if present().await {
        return Ok(());
    }
    if let Some(reference) = reference {
        git::fetch::reference(&repo.path, "origin", reference).await?;
        if present().await {
            return Ok(());
        }
    }
    git::fetch::reference(&repo.path, "origin", commit.as_str())
        .await
        .with_context(|| format!("the job's commit {commit} is not on origin"))?;
    Ok(())
}

/// Checks that the fetched head is the commit the forge reported.
/// Fetch the PR's head and record it as the fork's where `branch` of the
/// worktree at `path` pushes, so a review of the PR reads that head.
async fn record_fork_head(
    repo: &Repository,
    path: &std::path::Path,
    branch: &BranchName,
    head: &PullHead,
) -> Result<()> {
    let fetched = pull_head(repo, head).await?.at.commit;
    git::fork_head::record_head(path, branch, head.number, &fetched).await
}

pub(super) async fn pull_head(repo: &Repository, head: &PullHead) -> Result<Start> {
    let fetched = git::fetch::reference(&repo.path, "origin", &head.reference).await?;
    anyhow::ensure!(
        fetched == head.commit,
        "{} moved while its head was fetched; run the command again",
        head.number.selector()
    );
    Ok(Start {
        at: StartingCommit {
            commit: fetched,
            made_for: Some(MadeFor::Pr(head.number)),
        },
        directory: format!("pr-{}", head.number),
        name: SpaceName::derive(&format!("pr-{}", head.number), "workspace"),
        diff_ref: head.base.clone(),
    })
}

/// A tag is named by its name. A branch, or the default branch when `base`
/// named none, is named as the branch at the short commit, such as `main at
/// 84d4405`, in a directory such as `main-84d4405`. A bare commit is made
/// for nothing and named by its short commit.
fn named_start(commit: CommitId, base: Option<&str>, reference: &str) -> Start {
    let short = commit.abbreviated(7).to_owned();
    let branch = reference.strip_prefix(git::LOCAL_REFS).or_else(|| {
        reference
            .strip_prefix("refs/remotes/")
            .and_then(|remote| remote.split_once('/'))
            .map(|(_, branch)| branch)
    });
    let (directory, name, made_for) = match (reference.strip_prefix("refs/tags/"), branch) {
        (Some(tag), _) => (tag.to_owned(), tag.to_owned(), Some(tag.to_owned())),
        (None, Some(branch)) => (
            format!("{branch}-{short}"),
            format!("{branch} at {short}"),
            Some(base.unwrap_or(branch).to_owned()),
        ),
        (None, None) => (short.clone(), short, None),
    };
    Start {
        at: StartingCommit {
            commit,
            made_for: made_for.map(MadeFor::Ref),
        },
        directory,
        name: SpaceName::derive(&name, "workspace"),
        diff_ref: None,
    }
}

/// The workspace of a CI job at `commit`, in the job's space `space` named
/// `name`, at `path`: made for nothing, disposable and without setup, and
/// pending its checkout.
fn job_workspace(
    (space, name): (&SpaceId, SpaceName),
    repository_id: &RepositoryId,
    path: PathBuf,
    commit: &CommitId,
) -> Workspace {
    let at = StartingCommit {
        commit: commit.to_owned(),
        made_for: None,
    };
    let base = Base {
        commit: commit.to_owned(),
        reference: None,
    };
    let mut workspace = Workspace::record(
        space.clone(),
        repository_id.clone(),
        name,
        path,
        Head::Commit(at),
        WorkspaceState::Preparing,
    );
    workspace.checkout = Checkout::Pending {
        base: Some(base),
        git_dir: None,
    };
    workspace.setup_skipped = true;
    workspace.disposable = true;
    workspace
}

#[cfg(test)]
mod tests;
