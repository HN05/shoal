use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::links::issue::Claim;
use shoal_protocol::progress::Blocker;
use std::{collections::BTreeMap, path::PathBuf};

use anyhow::{Context as _, Result};

use crate::{
    connection::{self, Daemon},
    forge::items::reference::ItemInput,
    operations::{Followed, Following},
};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::Machine,
    model::{QueueEntry, Workspace},
    protocol::{
        CopySource, CreationOptions, OperationMethod,
        operations::{
            Ended, Failure, LaunchRequest, OperationRef, OperationSpec, Preparation, Prepared,
            Progress, QueuedLaunch, StartedWorkspace, WorkspaceStart,
        },
    },
    repository::Selector,
    space_names::SpaceSelector,
    state::WorkspaceState,
};

pub struct NewWorkspace {
    pub repository: Selector,
    pub start: WorkspaceStart,
    pub base: Option<String>,
    pub path: Option<PathBuf>,
    pub git_profile: Option<String>,
    /// The chat the workspace is created in.
    pub parent: Option<SpaceSelector>,
    /// The ID the workspace takes, which the caller recorded first.
    pub id: Option<SpaceId>,
    pub options: CreationOptions,
    pub issue: Option<ItemInput>,
    pub claim: Claim,
    pub pr: Option<ItemInput>,
    /// The agent its preparation queues, resolved under the workspace's
    /// settings.
    pub agent: Option<Box<LaunchRequest>>,
    pub queue_entry: Option<QueueEntryId>,
    /// The agent the caller starts itself once setup succeeds, which waits
    /// in the queue should setup fail.
    pub waiting: Option<Box<QueuedLaunch>>,
    /// What `agent` waits for besides the preparation. A new worktree waits
    /// for it too.
    pub blockers: Vec<Blocker>,
}

impl NewWorkspace {
    pub fn new(repository: Selector, start: WorkspaceStart) -> Self {
        Self {
            repository,
            start,
            base: None,
            path: None,
            git_profile: None,
            parent: None,
            id: None,
            options: CreationOptions::default(),
            issue: None,
            claim: Claim::Sole,
            pr: None,
            agent: None,
            queue_entry: None,
            waiting: None,
            blockers: Vec::new(),
        }
    }

    fn method(self, env: Option<BTreeMap<String, String>>) -> OperationMethod {
        let Self {
            repository,
            start,
            base,
            path,
            git_profile,
            parent,
            id,
            options,
            issue,
            claim,
            pr,
            agent,
            queue_entry,
            waiting,
            blockers,
        } = self;
        OperationMethod::StartWorkspace {
            repository,
            start,
            base,
            path,
            git_profile,
            parent,
            id,
            options,
            issue,
            claim,
            pr,
            agent,
            waiting,
            blockers,
            env,
            queue_entry,
        }
    }
}

pub struct NewChild {
    pub parent: SpaceSelector,
    /// Its new branch; a copy's defaults to one named after the copied
    /// workspace's.
    pub name: Option<String>,
    pub copy: Option<CopySource>,
    pub base: Option<String>,
    pub options: CreationOptions,
    pub issue: Option<ItemInput>,
    pub claim: Claim,
    /// The agent its preparation queues, resolved under the parent's
    /// settings.
    pub agent: Option<Box<LaunchRequest>>,
}

impl NewChild {
    pub fn new(parent: SpaceSelector, name: Option<String>) -> Self {
        Self {
            parent,
            name,
            copy: None,
            base: None,
            options: CreationOptions::default(),
            issue: None,
            claim: Claim::Sole,
            agent: None,
        }
    }

    fn method(self, env: Option<BTreeMap<String, String>>) -> OperationMethod {
        let Self {
            parent,
            name,
            copy,
            base,
            options,
            issue,
            claim,
            agent,
        } = self;
        OperationMethod::StartChild {
            parent,
            name,
            copy,
            base,
            options,
            issue,
            claim,
            agent,
            env,
        }
    }
}

pub enum Creation {
    Workspace(Box<NewWorkspace>),
    Child(NewChild),
}

impl From<NewWorkspace> for Creation {
    fn from(new: NewWorkspace) -> Self {
        Self::Workspace(Box::new(new))
    }
}

impl From<NewChild> for Creation {
    fn from(child: NewChild) -> Self {
        Self::Child(child)
    }
}

pub async fn create<'d, D: Daemon>(
    daemon: &'d D,
    creation: impl Into<Creation>,
    env: BTreeMap<String, String>,
) -> Result<Preparing<'d, D>> {
    let started = start(daemon, creation, Some(env)).await?;
    Preparing::follow(daemon, started).await
}

/// [`create`] without following the preparation, as for one that waits for
/// its agent's blockers. Without `env`, the preparation runs in the
/// daemon's environment.
pub async fn start<D: Daemon>(
    daemon: &D,
    creation: impl Into<Creation>,
    env: Option<BTreeMap<String, String>>,
) -> Result<StartedWorkspace> {
    let method = match creation.into() {
        Creation::Workspace(new) => (*new).method(env),
        Creation::Child(child) => child.method(env),
    };
    connection::request(daemon, method).await
}

/// Prepare `workspace`, or `worktree` its space writes in place of the one
/// it works in, taking `steps` in `env`.
pub async fn prepare<'d, D: Daemon>(
    daemon: &'d D,
    (workspace, worktree): (&Workspace, Option<WorktreeId>),
    steps: Preparation,
    env: BTreeMap<String, String>,
) -> Result<Preparing<'d, D>> {
    let spec = OperationSpec::Prepare {
        workspace: SpaceSelector::id(&workspace.id),
        worktree: worktree.clone(),
        steps,
    };
    let operation = crate::operations::start(daemon, spec, Some(env)).await?;
    let started = StartedWorkspace {
        operation: Some(operation),
        workspace: Box::new(workspace.clone()),
        reused: true,
        entry: None,
        warnings: Vec::new(),
    };
    let preparing = Preparing::follow(daemon, started).await?;
    Ok(Preparing {
        worktree,
        ..preparing
    })
}

pub struct Preparing<'d, D> {
    daemon: &'d D,
    workspace: Box<Workspace>,
    /// What it prepares in place of the worktree its space works in.
    worktree: Option<WorktreeId>,
    reused: bool,
    entry: Option<Box<QueueEntry>>,
    warnings: Vec<String>,
    operation: OperationRef,
    following: Following,
    /// The failure it ended with, kept until the workspace it left is read.
    failed: Option<Failure>,
}

impl<'d, D: Daemon> Preparing<'d, D> {
    /// Refuses a preparation that waits, which has nothing to follow yet.
    pub async fn follow(daemon: &'d D, started: StartedWorkspace) -> Result<Self> {
        let StartedWorkspace {
            operation,
            workspace,
            reused,
            entry,
            warnings,
        } = started;
        let operation = operation.with_context(|| {
            let waits = workspace.preparation_waits.as_ref();
            let waits = waits.map_or_else(|| "its turn".to_owned(), ToString::to_string);
            format!("the preparation of {} waits for {waits}", workspace.name)
        })?;
        // Named with its workspace, it is followed on whichever machine
        // runs that workspace.
        let operation = OperationRef::in_space(operation, SpaceSelector::id(&workspace.id));
        let following = Following::open(daemon, operation.clone(), 0).await?;
        Ok(Self {
            daemon,
            workspace,
            worktree: None,
            reused,
            entry,
            warnings,
            operation,
            following,
            failed: None,
        })
    }

    /// The workspace as it was before its preparation.
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub fn entry(&self) -> Option<&QueueEntry> {
        self.entry.as_deref()
    }

    pub fn reused(&self) -> bool {
        self.reused
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn operation(&self) -> &OperationRef {
        &self.operation
    }

    /// The next step or line its processes wrote, or how it ended. Cancelling
    /// it, as `tokio::select!` does, loses nothing. A removal of the workspace
    /// fails it, since nothing is left to prepare.
    pub async fn next(&mut self) -> Result<Followed<Result<Prepared, Unprepared>>> {
        if self.failed.is_none() {
            match self.following.next().await? {
                Followed::Event(event) => return Ok(Followed::Event(event)),
                Followed::Ended(Ended::Succeeded(outcome)) => {
                    return Ok(Followed::Ended(Ok(Prepared::try_from(*outcome)?)));
                }
                Followed::Ended(Ended::Failed(Failure::Removed { .. })) => {
                    return Err(removed(&self.workspace));
                }
                Followed::Ended(Ended::Failed(failure)) => self.failed = Some(failure),
            }
        }
        Ok(Followed::Ended(Err(self.unprepared().await?)))
    }

    pub async fn finish(
        mut self,
        mut progress: impl FnMut(Progress),
    ) -> Result<Result<Prepared, Unprepared>> {
        loop {
            match self.next().await? {
                Followed::Event(event) => progress(event.progress),
                Followed::Ended(ended) => return Ok(ended),
            }
        }
    }

    async fn unprepared(&mut self) -> Result<Unprepared> {
        let selector = SpaceSelector::id(&self.workspace.id);
        let inspection = crate::workspaces::inspect_in(selector, self.worktree.clone())
            .send(self.daemon)
            .await?;
        let failure = self.failed.take().context("the preparation did not fail")?;
        Ok(Unprepared {
            workspace: Box::new(inspection.workspace),
            machine: inspection.machine,
            failure,
        })
    }
}

fn removed(workspace: &Workspace) -> anyhow::Error {
    shoal_protocol::protocol::RemoteError {
        code: shoal_protocol::protocol::ErrorCode::NotFound,
        message: format!(
            "{} was removed before its preparation finished",
            workspace.name
        ),
    }
    .into()
}

#[derive(Debug)]
pub struct Unprepared {
    pub workspace: Box<Workspace>,
    pub machine: Option<Machine>,
    pub failure: Failure,
}

impl Unprepared {
    /// Whether setup finished before the failure, as one in the post-setup
    /// hook, leaving the workspace ready. Otherwise setup waits for a retry
    /// or a skip.
    pub fn set_up(&self) -> bool {
        self.workspace.state == WorkspaceState::Ready
    }
}

#[cfg(test)]
mod tests;
