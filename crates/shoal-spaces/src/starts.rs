//! Starting a new space through one sequence, whoever starts it. Only the
//! preparation of the worktree it asks for depends on what it has. See
//! `docs/design/spaces.md`.
mod agent;
mod failures;
mod home;
mod link;
mod name;
mod preparation;
mod queue;
pub mod waiting;
mod worktree;

pub use agent::Preparing;
pub use home::{Home, Recorded};
pub use link::StartIssue;
use shoal_protocol::launches::PooledSpace;
pub use waiting::note_stopped;
pub use worktree::{Child, Opening, Worktree};

use crate::Spaces;
use crate::daemon::Daemon;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::priority::Priority;
use shoal_protocol::{
    protocol::{Launched, Started},
    space_names::{SpaceName, SpaceSelector},
};

use crate::{
    model::{QueueEntry, Repository, Space},
    protocol::operations::{LaunchRequest, StartedWorkspace},
    repository::Selector,
    scope::{Caller, ScopeRefusal},
};

/// Where it goes, its name and parent, the issue it starts on, and what
/// follows its recording.
pub struct SpaceStart<'a> {
    pub home: Home<'a>,
    pub new: NewSpace,
    pub issue: Option<StartIssue>,
    pub preparing: Preparing<LaunchRequest>,
    /// Why the caller's terminal could place no agent in the background,
    /// which refuses a start once its agent resolves.
    pub unplaceable: Option<String>,
}

pub struct NewSpace {
    pub labels: shoal_protocol::labels::Labels,
    pub name: Option<SpaceName>,
    pub parent: SpaceId,
    pub priority: Option<Priority>,
    /// Whether its removal keeps nothing for `shoal restore`.
    pub disposable: bool,
    /// The space of a pooled start, which every machine that records the
    /// start records under its ID and number.
    pub pooled: Option<PooledSpace>,
    /// The spaces whose worktrees it reads from its start.
    pub reads: Vec<SpaceSelector>,
}

impl Default for NewSpace {
    fn default() -> Self {
        Self {
            labels: Default::default(),
            name: None,
            parent: SpaceId::root(),
            priority: None,
            disposable: false,
            pooled: None,
            reads: Vec::new(),
        }
    }
}

/// As the start left it, with its agent's queue entry, what linking its
/// issue warned of, and how its agent starts.
pub struct StartedSpace {
    pub space: Space,
    pub entry: Option<Box<QueueEntry>>,
    pub warnings: Vec<String>,
    pub started: Started,
}

impl StartedSpace {
    pub fn launched(self) -> Launched {
        Launched {
            space: Box::new(self.space),
            entry: self.entry,
            warnings: self.warnings,
            start: self.started,
            machine: None,
            placement: None,
        }
    }

    /// With the operation preparing it.
    pub fn into_workspace(self) -> Result<StartedWorkspace> {
        let Started::Preparing { operation, reused } = self.started else {
            bail!("the start began no workspace");
        };
        let workspace =
            (self.space.into_workspace().ok()).context("the start began no workspace")?;
        Ok(StartedWorkspace {
            operation,
            workspace: Box::new(workspace),
            reused,
            entry: self.entry,
            warnings: self.warnings,
        })
    }
}

impl Spaces {
    pub async fn start_space(
        &self,
        daemon: &Arc<dyn Daemon>,
        start: SpaceStart<'_>,
        caller: &Caller,
    ) -> Result<StartedSpace> {
        let SpaceStart {
            home,
            mut new,
            issue,
            preparing,
            unplaceable,
        } = start;
        let repository = home.repository.clone();
        let mut preparing = self
            .resolve_start_agent(&**daemon, &home, &new.parent, preparing)
            .await?;
        if let (Some(_), Some(refusal)) = (&preparing.agent, unplaceable) {
            bail!("{refusal}");
        }
        preparing.work_on(issue.as_ref());
        let named = new.name.take();
        new.name = (self.start_name(&**daemon, &home, named, issue.as_ref(), &preparing)).await?;
        (self.check_start(&**daemon, repository.as_ref(), &preparing, caller)).await?;
        let named_reads = std::mem::take(&mut new.reads);
        let reads = self.check_reads(&**daemon, caller, &named_reads).await?;
        // A pooled start settled its issue's claim where it was first
        // recorded, under the ID every machine records it with again.
        if new.pooled.is_none() {
            let parent = &new.parent;
            (self.check_start_claim(&**daemon, &home, issue.as_ref(), parent)).await?;
        }
        let edits = new.pooled.as_ref().map(|pooled| pooled.edits.clone());
        if edits.is_some() {
            preparing.admit_claimed();
        }
        let asked = new.priority;
        let given = self.given_priority(&**daemon, caller, asked).await?;
        let agent = preparing.agent.as_deref();
        let mut recorded = self
            .record_space(&**daemon, home, new, agent, caller)
            .await?;
        if let Some(edits) = edits {
            self.inherit_blocker_edits(&recorded.space.id, *edits, &preparing.blockers.named)
                .await?;
        }
        let (read, read_warnings) =
            (self.read_for_start(&**daemon, &recorded.space.id, &reads)).await;
        if let Some(read) = read {
            recorded.space.accesses = read;
        }
        // A reopened workspace keeps its priority unless one was asked for.
        let priority = if recorded.reused { asked } else { given };
        self.give_priority(&recorded.space.id, priority).await?;
        let mut started = (self.begin_recorded(daemon, recorded, issue, preparing, caller)).await?;
        started.warnings.extend(read_warnings);
        Ok(started)
    }

    /// Refuses before anything is recorded where `caller` may not queue the
    /// agent as `preparing` says, or the work the agent waits for cannot
    /// hold it.
    async fn check_start(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&RepositoryId>,
        preparing: &Preparing,
        caller: &Caller,
    ) -> Result<()> {
        ensure!(
            preparing.blockers.is_empty() || preparing.agent.is_some(),
            "--add-blocker queues an agent; name one with --agent"
        );
        (self.authorize_start_agent(daemon, caller, preparing, repository)).await?;
        match preparing.blockers.is_empty() {
            true => Ok(()),
            false => {
                let blockers = preparing.blockers.clone().all();
                daemon.queue().check_blockers(repository, blockers).await
            }
        }
    }

    /// Links it to `issue`, queues the agent, which waits for the
    /// preparation, and starts preparing a workspace.
    pub async fn begin_recorded(
        &self,
        daemon: &Arc<dyn Daemon>,
        recorded: Recorded,
        issue: Option<StartIssue>,
        mut preparing: Preparing,
        caller: &Caller,
    ) -> Result<StartedSpace> {
        (self.ensure_start_agent_held(&**daemon, &recorded.space, &preparing, caller)).await?;
        self.ensure_start_may_replace(&**daemon, &recorded.space, &preparing, caller)
            .await?;
        let warnings = self
            .link_start_issue(&**daemon, &recorded, issue, caller)
            .await?;
        let admission = self
            .queue_space_agent(&**daemon, &recorded, &mut preparing)
            .await?;
        let (space, started) = self
            .prepare_space(daemon, &recorded, preparing, admission.as_ref(), caller)
            .await?;
        let entry = admission.and_then(|admission| admission.entry);
        Ok(StartedSpace {
            space,
            entry: entry.map(Box::new),
            warnings,
            started,
        })
    }

    /// Only where the agent replaces the stopped agent of the reopened
    /// `space` and the caller may not discard that agent.
    async fn ensure_start_may_replace(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        preparing: &Preparing,
        caller: &Caller,
    ) -> Result<()> {
        let replaces = (preparing.agent.as_ref()).is_some_and(|agent| agent.replace);
        if !replaces {
            return Ok(());
        }
        let mut selector = SpaceSelector::id(&space.id);
        let allowed = daemon
            .agents()
            .ensure_may_replace(caller, &mut selector, true)
            .await;
        ScopeRefusal::of(allowed)
    }

    /// A new one, or the one on its branch or PR head.
    pub async fn start_workspace(
        &self,
        daemon: &Arc<dyn Daemon>,
        repository: Selector,
        mut opening: Opening<'_>,
        preparing: Preparing<LaunchRequest>,
        caller: &Caller,
    ) -> Result<StartedWorkspace> {
        let repo = daemon.repositories().repository(repository).await?;
        let issue = (self.read_start_issue(&**daemon, &repo, &preparing)).await?;
        let new = NewSpace {
            labels: opening.new.options.labels.clone(),
            name: opening.new.options.name.take(),
            parent: opening.parent.clone(),
            priority: opening.new.options.priority,
            disposable: opening.new.options.disposable,
            pooled: None,
            reads: Vec::new(),
        };
        let home = Home {
            repository: Some(repo.id),
            worktree: Some(Worktree::Opening(Box::new(opening))),
        };
        let start = SpaceStart {
            home,
            new,
            issue,
            preparing,
            unplaceable: None,
        };
        self.start_space(daemon, start, caller)
            .await?
            .into_workspace()
    }

    /// On its base or a copy, leaving out what its options say.
    pub async fn start_child(
        &self,
        daemon: &Arc<dyn Daemon>,
        parent: &SpaceSelector,
        mut child: Child,
        preparing: Preparing<LaunchRequest>,
        caller: &Caller,
    ) -> Result<StartedWorkspace> {
        let (parent, repo) = self
            .child_parent(&**daemon, parent, child.copy.as_ref())
            .await?;
        let issue = (self.read_start_issue(&**daemon, &repo, &preparing)).await?;
        let new = NewSpace {
            labels: child.options.labels.clone(),
            name: child.options.name.take(),
            parent: parent.id,
            priority: child.options.priority,
            disposable: child.options.disposable,
            pooled: None,
            reads: Vec::new(),
        };
        let start = SpaceStart {
            home: Home {
                repository: Some(repo.id),
                worktree: Some(Worktree::Child(child)),
            },
            new,
            issue,
            preparing,
            unplaceable: None,
        };
        self.start_space(daemon, start, caller)
            .await?
            .into_workspace()
    }

    /// The issue `preparing` names, claimed as it says.
    async fn read_start_issue(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        preparing: &Preparing<LaunchRequest>,
    ) -> Result<Option<StartIssue>> {
        let Some(issue) = &preparing.issue else {
            return Ok(None);
        };
        let checkout = &repository.path;
        let read = StartIssue::from(daemon.items().read_open_issue(checkout, issue).await?);
        Ok(Some(StartIssue {
            claim: preparing.claim,
            ..read
        }))
    }
}

#[cfg(test)]
mod tests;
