use crate::Spaces;
use crate::config::modes::BuildOutputs;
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
        Access, Base, Checkout, Head, MadeFor, OpenedWorkspace, Repository, StartingCommit,
        Workspace,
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
    diff_ref: Option<String>,
}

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

pub struct NewRecord {
    pub id: Option<SpaceId>,
    pub worktree: Option<WorktreeId>,
    /// Where the worktree goes; a directory named after where it starts
    /// otherwise.
    pub path: Option<std::path::PathBuf>,
    pub place: NewPlace,
}

#[derive(Debug)]
pub enum NewPlace {
    /// A new space below `parent`, with `access` to the worktree it works in.
    Below {
        parent: SpaceId,
        access: Access,
    },
    HeldBy(super::creation::Holder),
    Replacing(Box<dyn super::creation::ReplacedChat>),
}

impl NewPlace {
    pub(crate) fn of(
        converts: Option<Box<dyn super::creation::ReplacedChat>>,
        held_by: Option<super::creation::Holder>,
        (parent, access): (SpaceId, Access),
    ) -> Self {
        match (converts, held_by) {
            (Some(chat), _) => Self::Replacing(chat),
            (None, Some(holder)) => Self::HeldBy(holder),
            (None, None) => Self::Below { parent, access },
        }
    }

    pub(crate) fn below(parent: SpaceId) -> Self {
        Self::Below {
            parent,
            access: Access::Write,
        }
    }

    pub(crate) fn into_new_workspace(self) -> NewWorkspace<'static> {
        match self {
            Self::Below { parent, access } => NewWorkspace {
                parent,
                access,
                ..Default::default()
            },
            Self::HeldBy(holder) => NewWorkspace {
                held_by: Some(holder),
                ..Default::default()
            },
            Self::Replacing(chat) => NewWorkspace {
                converts: Some(chat),
                ..Default::default()
            },
        }
    }
}

impl Spaces {
    pub async fn create_commit_workspace(
        &self,
        daemon: &dyn Daemon,
        repository: crate::repository::Selector,
        (parent, caller): (SpaceId, &Caller),
        start: CommitStart,
        options: CreationOptions,
    ) -> Result<Workspace> {
        let new = NewWorkspace {
            options,
            parent,
            ..Default::default()
        };
        (self.create_commit_workspace_as(daemon, repository, caller, start, new)).await
    }

    pub(crate) async fn create_commit_workspace_as(
        &self,
        daemon: &dyn Daemon,
        repository: crate::repository::Selector,
        caller: &Caller,
        start: CommitStart,
        new: NewWorkspace<'_>,
    ) -> Result<Workspace> {
        let priority = self
            .given_priority(daemon, caller, new.options.priority)
            .await?;
        let workspace = self
            .create_at_commit_start(daemon, repository, start, new)
            .await?;
        self.give_priority(&workspace.id, priority).await?;
        Ok(workspace)
    }

    pub(crate) async fn create_at_commit_start(
        &self,
        daemon: &dyn Daemon,
        repository: crate::repository::Selector,
        start: CommitStart,
        new: NewWorkspace<'_>,
    ) -> Result<Workspace> {
        // Check before resolving the start, which may fetch: a scoped
        // process reaches only its own repository.
        self.ensure_parent_repository(daemon, &repository, &new.parent)
            .await?;
        let (repo, git) = daemon.repositories().lock_repository(repository).await?;
        self.create_at_start(daemon, &repo, start, new, git).await
    }

    /// Moves a reused workspace to `head` when the PR's head moved unless it is
    /// a branch workspace, so there is at most one per PR. A scoped `caller`
    /// takes over no workspace outside its scope.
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

    pub(crate) async fn create_at_start(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        start: CommitStart,
        NewWorkspace {
            parent,
            options,
            pending,
            path,
            git_profile,
            converts,
            held_by,
            access,
            worktree,
            files,
            outputs,
            ..
        }: NewWorkspace<'_>,
        git: gates::Gate,
    ) -> Result<Workspace> {
        self.check_git_profile(git_profile)?;
        // Recorded with its parent, so one whose creation fails is still
        // there.
        let start = self.resolve_start(repo, start).await?;
        let head = start.at.commit.clone();
        let name = match &options.name {
            Some(given) => given.checked()?,
            None => start.name,
        };
        let mode = (converts.as_ref()).and_then(|converting| converting.mode().cloned());
        let new = NewRecord {
            id: None,
            worktree,
            path,
            place: NewPlace::of(converts, held_by, (parent, access)),
        };
        let plan = PendingWorktree::commit((head, files), git_profile, (mode, outputs));
        let workspace = self
            .record_commit_workspace(
                daemon,
                repo,
                (&start.directory, name),
                (start.at, start.diff_ref),
                (new, WorktreePlan::pending(plan, pending)),
                options,
            )
            .await?;
        if pending {
            return self.reread(&workspace.workspace).await;
        }
        self.create_recorded_worktree(daemon, repo, workspace, git)
            .await
    }

    /// The job's workspace is made for nothing, so no PR reuses it, and is
    /// disposable, without setup. A workspace an earlier claim recorded in
    /// `space` before a crash cut it off, which is still pending, is taken
    /// again, so the claim can be repeated.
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
        let pending = PendingWorktree::commit(
            (commit.to_owned(), None),
            None,
            (None, BuildOutputs::Seeded),
        );
        let workspace = self.insert_in_task(daemon, workspace, pending).await?;
        Ok(RecordedJobWorkspace {
            repo,
            workspace,
            git,
        })
    }

    async fn pending_job_workspace(
        &self,
        space: &SpaceId,
        repository: &RepositoryId,
    ) -> Option<Workspace> {
        let workspace = self.workspace_by_id(space).await.ok()?;
        let pending = workspace.checkout.is_pending() && workspace.repository_id() == repository;
        pending.then_some(workspace)
    }

    /// The seed clone still happens.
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

    /// The caller holds the Git gate. The lifecycle reservation excludes
    /// removal, restores and new commands meanwhile.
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

    /// The lifecycle reservation excludes removal meanwhile.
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

    pub(super) async fn record_starting_commit(
        &self,
        id: &SpaceId,
        commit: CommitId,
    ) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |db| {
                set_starting_commit(db, &id, commit);
                Ok(())
            })
            .await
    }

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
        let plan = PendingWorktree::restore(kept.worktree.checkpoint.number, kept.outputs);
        let workspace = self
            .record_commit_workspace(
                daemon,
                &repo,
                (&directory, kept.name.clone()),
                (at, diff_ref),
                (new, WorktreePlan::Create(plan)),
                CreationOptions {
                    skip_setup: kept.worktree.setup_skipped || held,
                    labels: kept.space_labels.cloned().unwrap_or_default(),
                    disposable: kept.disposable,
                    ..Default::default()
                },
            )
            .await?;
        self.create_recorded_worktree(daemon, &repo, workspace, git)
            .await
    }

    /// The caller holds the repository's Git gate.
    async fn record_commit_workspace(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        (directory, name): (&str, SpaceName),
        (at, diff_ref): (StartingCommit, Option<String>),
        (new, plan): (NewRecord, WorktreePlan),
        options: CreationOptions,
    ) -> Result<RecordedWorkspace> {
        let chosen = new.path.is_none();
        let path = (self.new_workspace_path(daemon, repo, directory, new.path)).await?;
        let holder = match &new.place {
            NewPlace::HeldBy(holder) => Some(holder.space.clone()),
            NewPlace::Below { .. } | NewPlace::Replacing(_) => None,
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
        workspace.labels = options.labels.clone();
        workspace.disposable = options.disposable;
        let placement = self.placement(daemon, new.place).await?;
        (self.insert_placed(daemon, workspace, None, placement, (plan, chosen))).await
    }

    pub(super) async fn materialize_commit_worktree(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        head: &CommitId,
        files: Option<&RestoredFiles>,
        git_profile: Option<&str>,
    ) -> Result<Configured> {
        git::detached::add_workspace(&repo.path, &workspace.path, head.as_str()).await?;
        self.configure_worktree(daemon, workspace, files, git_profile)
            .await
    }

    async fn resolve_start(&self, repo: &Repository, start: CommitStart) -> Result<Start> {
        match start {
            CommitStart::Revision(base) => {
                let base = self.commit_base(&repo.id, base).await?;
                self.resolve_revision(repo, base.as_deref()).await
            }
            CommitStart::PullHead(head) => pull_head(repo, &head).await,
        }
    }

    /// A tag or commit that does not resolve makes `origin` fetch with its tags
    /// once before trying again.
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

/// A deleted ref, such as a merged PR's base branch, leaves the diff comparing
/// with the starting commit.
async fn surviving_ref(repo: &Repository, reference: Option<&str>) -> Result<Option<String>> {
    let Some(reference) = reference else {
        return Ok(None);
    };
    Ok(git::ref_exists(&repo.path, reference)
        .await?
        .then(|| reference.to_owned()))
}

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

/// Checks that the fetched head is the commit the forge reported. Records it as
/// the fork's where `branch` pushes, so a review of the PR reads that head.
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

/// Records that the commit workspace `id` starts at `commit`, which its diff
/// compares with.
pub(in crate::workspace) fn set_starting_commit(
    db: &shoal_store::Write<'_>,
    id: &SpaceId,
    commit: CommitId,
) {
    crate::spaces::records::update_workspace(db, id, |row| {
        if let StoredHead::Commit { commit: start, .. } = &mut row.head {
            *start = commit.clone();
        }
        match row.base_mut() {
            Some(base) => base.commit = commit,
            None => row.set_base(StoredBase {
                commit,
                reference: None,
                merged_head: None,
            }),
        }
    });
}

#[cfg(test)]
mod tests;
