//! Where a launch's new space works: its repository, or none, the worktree
//! the start asks for, and the issue it starts on. A launch that names no
//! branch or issue starts without a worktree, and its agent adds one once it
//! knows the work.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use shoal_protocol::launches::{ItemChoice, Launch, Setup};

use super::{
    blockers::AgentWork,
    shape::Shape,
    space::{Placed, Placement},
};
use crate::{
    forge::items::reference::ItemInput,
    model::{Repository, Workspace},
    scope::Caller,
    start_plan::Creation,
    starts::StartIssue,
};
use shoal_core::launches;

pub mod check;

/// Its repository, none for a space without one, what its worktree is
/// created from where the shape opens one, and the issue it starts on,
/// read.
pub(super) struct Settled {
    pub repo: Option<Repository>,
    pub creation: Option<Creation>,
    pub issue: Option<StartIssue>,
}

impl Settled {
    /// What its agent starts on.
    pub fn agent_work(&self) -> AgentWork<'_> {
        let repository = self.repo.as_ref().map(|repo| &repo.id);
        AgentWork::on(repository, self.issue.as_ref())
    }
}

/// A new space, or the existing workspace that has the branch the launch
/// names.
pub(super) enum Settling {
    New(Box<Settled>),
    Existing(Box<Workspace>),
}

impl Settling {
    /// What the agent of the space it settles starts on.
    pub fn agent_work(&self) -> AgentWork<'_> {
        match self {
            Self::New(settled) => settled.agent_work(),
            Self::Existing(workspace) => AgentWork::of(workspace),
        }
    }
}

/// How far settling reads: a start fetches a PR's branches and refuses an
/// item a picker has yet to choose, which a check leaves open.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    Start,
    Check,
}

impl Reading {
    pub fn fetches(self) -> bool {
        self == Self::Start
    }

    fn picks(self) -> bool {
        self == Self::Check
    }
}

impl Spaces {
    /// The existing workspace that has the branch the launch names starts
    /// its own agent instead. A start whose worktree has no branch or issue
    /// to start on begins without one.
    pub(super) async fn place_space(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        shape: &Shape,
        caller: &Caller,
    ) -> Result<Placed> {
        let settled = match self
            .settle_home(daemon, launch, shape, Reading::Start, caller)
            .await?
        {
            Settling::New(settled) => *settled,
            Settling::Existing(workspace) => {
                let worker = super::workspace::on_branch(launch, &workspace);
                return Ok(Placed::Worker(Box::new(worker)));
            }
        };
        let Settled {
            repo,
            creation,
            issue,
        } = settled;
        let worktree = match creation {
            Some(creation) if issue.is_some() || !creation.unsettled() => Some(creation.opening()?),
            Some(_) => {
                ensure_starts_without_worktree(launch)?;
                None
            }
            None => None,
        };
        Ok(Placed::New(Box::new(Placement {
            repository: repo.map(|repo| repo.id),
            worktree,
            issue,
        })))
    }

    /// Settles the worktree where the shape opens one.
    pub(super) async fn settle_home(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        shape: &Shape,
        reading: Reading,
        caller: &Caller,
    ) -> Result<Settling> {
        if shape.worktree && !shape.branch {
            return self
                .settle_at_commit(daemon, launch, shape, reading, caller)
                .await;
        }
        if shape.worktree {
            return self.settle_workspace(daemon, launch, reading, caller).await;
        }
        ensure_starts_without_worktree(launch)?;
        if !shape.repository {
            launches::ensure_no_repository(launch, &shape.mode)?;
            return Ok(Settling::New(Box::new(Settled {
                repo: None,
                creation: None,
                issue: None,
            })));
        }
        let (repo, issue) = self
            .settle_checkout(daemon, launch, shape, reading, caller)
            .await?;
        Ok(Settling::New(Box::new(Settled {
            repo: Some(repo),
            creation: None,
            issue,
        })))
    }

    /// For a shape whose worktree is at a commit: the repository and issue
    /// as a chat's, with a worktree at the launch's base.
    async fn settle_at_commit(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        shape: &Shape,
        reading: Reading,
        caller: &Caller,
    ) -> Result<Settling> {
        let (repo, issue) = self
            .settle_checkout(daemon, launch, shape, reading, caller)
            .await?;
        let creation = Creation {
            base: launch.base.clone(),
            at_commit: true,
            ..Creation::default()
        };
        Ok(Settling::New(Box::new(Settled {
            repo: Some(repo),
            creation: Some(creation),
            issue,
        })))
    }

    /// For a shape that opens no worktree: the repository it names, or that
    /// of its issue or of where it was made, and the issue, which it takes
    /// only as the launch names it.
    async fn settle_checkout(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        shape: &Shape,
        reading: Reading,
        caller: &Caller,
    ) -> Result<(Repository, Option<StartIssue>)> {
        let (named, issue) = launches::chat_target(
            launch.target.clone(),
            launch.repository.clone(),
            launch.issue.clone(),
        )?;
        let issue = named_issue(issue, reading.picks())?;
        let state = self.launch_state(daemon, launch, caller).await?;
        let target = self.target(daemon, launch, named, issue, &state).await?;
        let issue = match &target.issue {
            Some(issue) => {
                let by_url = shape.takes_unread_issue(launch);
                let read = self.launch_issue(daemon, issue, (&target.repo.id, by_url), caller);
                Some(read.await?)
            }
            None => None,
        };
        Ok((target.repo, issue))
    }
}

/// Refuses what only a worktree takes: a repository's setup, which works on
/// its setup branch, and what opens or shapes a new workspace's branch.
fn ensure_starts_without_worktree(launch: &Launch) -> Result<()> {
    ensure!(
        launch.setup != Some(Setup::Repository),
        "a repository's setup starts in a workspace on its setup branch"
    );
    launches::ensure_begins_as_chat(launch)
}

/// Only one the launch names, since a pick needs a terminal. It stays open
/// where the launch `picks`.
fn named_issue(issue: Option<ItemChoice>, picks: bool) -> Result<Option<ItemInput>> {
    match issue {
        Some(ItemChoice::Pick) => {
            ensure!(
                picks,
                "missing issue; pass --issue <number or URL> in non-interactive mode"
            );
            Ok(None)
        }
        Some(ItemChoice::Named(issue)) => Ok(Some(issue)),
        None => Ok(None),
    }
}
