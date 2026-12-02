//! A launch that starts its agent in a new space: the place its kind
//! decides, then the one sequence every new space's start takes. See
//! `docs/design/spaces.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::daemon::OpenIssue;
use crate::scope::Requester;
use shoal_protocol::progress::Blocker;
use std::sync::Arc;

use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{Launch, LaunchSource};
use shoal_protocol::links::issue::Claim;
use shoal_protocol::protocol::Launched;
use shoal_protocol::space_names::SpaceName;

use super::{blockers::AgentWork, shape::Shape};
use crate::{
    config::modes::ModeName,
    forge::items::reference::ItemInput,
    model::SpaceKind,
    protocol::operations::{LaunchRequest, WorkspaceStart},
    {
        scope::{Caller, ScopeRefusal},
        starts::{Home, NewSpace, Opening, Preparing, SpaceStart, StartIssue, StartedSpace},
        workspace::NewWorkspace,
    },
};
use shoal_core::launches;

/// Where the space lives, and the issue it starts on, read.
pub(super) struct Placement {
    pub home: PlacedHome,
    pub issue: Option<StartIssue>,
}

impl Placement {
    /// Whether it reopens an existing workspace, which keeps its place.
    pub(super) fn reopens(&self) -> bool {
        matches!(
            &self.home,
            PlacedHome::Workspace(_, opening) if matches!(opening.start, WorkspaceStart::Workspace(_))
        )
    }
}

/// Below the space the launch names, which `caller`'s scope must reach,
/// else below the caller's own. A reopened workspace keeps its place.
async fn place_parent(
    daemon: &dyn Daemon,
    launch: &mut Launch,
    placement: &Placement,
    caller: &Caller,
) -> Result<()> {
    if placement.reopens() {
        return Ok(());
    }
    daemon
        .coordination()
        .parent_below(daemon.coordination_daemon(), caller, &mut launch.parent)
        .await
}

pub(super) enum PlacedHome {
    Chat(Home<'static>),
    Workspace(RepositoryId, crate::start_plan::Opening),
}

/// The agent it queues, if any, with what holds it, and whether nothing
/// follows its preparation, which may then wait for disk space.
pub(super) struct Follows {
    pub agent: Option<LaunchRequest>,
    pub blockers: Vec<Blocker>,
    pub unfollowed: bool,
}

pub(super) enum Placed {
    New(Placement),
    /// The worker of the existing workspace that has the branch it names.
    Worker(Launch),
    /// A launch of a workspace that names no branch or issue begins as a
    /// chat in its own shape.
    Chat(Launch, Shape),
}

impl Spaces {
    pub(super) async fn launch_space(
        &self,
        daemon: &Arc<dyn Daemon>,
        launch: Launch,
        shape: Shape,
        source: LaunchSource,
        caller: &Caller,
    ) -> Result<Launched> {
        let placed = match shape.kind {
            SpaceKind::Chat => Placed::New(
                self.chat_placement(&**daemon, &launch, &shape, caller)
                    .await?,
            ),
            SpaceKind::Workspace => {
                self.workspace_placement(&**daemon, &launch, &shape, caller)
                    .await?
            }
        };
        let placement = match placed {
            Placed::New(placement) => placement,
            Placed::Worker(worker) => {
                return self
                    .launch_worker(&**daemon, worker, shape, source, caller)
                    .await;
            }
            Placed::Chat(chat, shape) => {
                return Box::pin(self.launch_space(daemon, chat, shape, source, caller)).await;
            }
        };
        let follows = self.agent_follows(&**daemon, &launch, (&shape, source), &placement, caller);
        let follows = follows.await?;
        let started = self.start_placed(daemon, launch, placement, follows, caller);
        Ok(started.await?.launched())
    }

    /// Its agent, held by what blocks the work it starts on in its
    /// `placement`.
    async fn agent_follows(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        (shape, source): (&Shape, LaunchSource),
        placement: &Placement,
        caller: &Caller,
    ) -> Result<Follows> {
        let repository = match &placement.home {
            PlacedHome::Chat(home) => self.home_repository(daemon, home).await?,
            PlacedHome::Workspace(repository, _) => Some(repository.clone()),
        };
        let work = AgentWork::on(repository.as_ref(), placement.issue.as_ref());
        Ok(Follows {
            agent: Some(agent_request(launch, &shape.mode, source)),
            blockers: (self.launch_blockers(daemon, launch, work, caller)).await?,
            unfollowed: true,
        })
    }

    pub(super) async fn start_placed(
        &self,
        daemon: &Arc<dyn Daemon>,
        mut launch: Launch,
        placement: Placement,
        follows: Follows,
        caller: &Caller,
    ) -> Result<StartedSpace> {
        ScopeRefusal::of(place_parent(&**daemon, &mut launch, &placement, caller).await)?;
        let mut profile = None;
        let start = self.launch_start(&**daemon, launch, placement, follows, &mut profile);
        let mut start = start.await?;
        // A scope that reaches every space confines no copy or reopen.
        if !caller.reaches_every_space() {
            ScopeRefusal::of(self.confine_launch(&**daemon, caller, &mut start).await)?;
        }
        self.gates.admit()?;
        self.start_space(daemon, start, caller).await
    }

    /// Keeps the workspace's Git profile in `profile`.
    async fn launch_start<'a>(
        &self,
        daemon: &dyn Daemon,
        launch: Launch,
        Placement { home, issue }: Placement,
        Follows {
            agent,
            blockers,
            unfollowed,
        }: Follows,
        profile: &'a mut Option<String>,
    ) -> Result<SpaceStart<'a>> {
        let (home, pr, name) = placed_home(home, launch.name.clone(), profile);
        let issue = issue.map(|issue| StartIssue {
            claim: launch.claim,
            ..issue
        });
        let new = NewSpace {
            name,
            parent: self.parent_space_id(daemon, launch.parent.as_ref()).await?,
            priority: launch.priority,
            disposable: launch.disposable,
            pooled: (launch.pooled.as_ref()).and_then(|pooled| pooled.space.clone()),
        };
        let preparing = Preparing {
            issue: None,
            claim: Default::default(),
            pr,
            agent: agent.map(Box::new),
            waiting: None,
            queue_entry: None,
            blockers,
            unfollowed,
            env: launch.setup_env,
        };
        Ok(SpaceStart {
            home,
            new,
            issue,
            preparing,
            unplaceable: launch.unplaceable,
        })
    }

    /// A workspace copies only one `caller` reaches, and reopens only one
    /// below its own.
    async fn confine_launch(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        start: &mut SpaceStart<'_>,
    ) -> Result<()> {
        let Home::Opening(_, opening) = &mut start.home else {
            return Ok(());
        };
        daemon
            .coordination()
            .confine_workspace_source(daemon.coordination_daemon(), caller, &mut opening.start)
            .await
    }

    /// Read as `caller` reads it. Where the place takes an unread issue
    /// `by_url`, as a chat does, which needs no title, an issue it cannot
    /// read is taken by the URL its number has in the repository, which the
    /// agent's start reads again. One without even that is refused, since
    /// nothing could read it, and so is a closed one.
    pub(super) async fn launch_issue(
        &self,
        daemon: &dyn Daemon,
        input: &ItemInput,
        (repository, by_url): (&RepositoryId, bool),
        caller: &Caller,
    ) -> Result<StartIssue> {
        let context = self.launch_read_context(repository, caller).await?;
        let error = match daemon
            .items()
            .issue_details(&context, input, false, caller)
            .await
        {
            Ok(issue) => {
                let (url, title, labels) = (issue.url, issue.title, issue.labels);
                return Ok(OpenIssue { url, title, labels }.into());
            }
            Err(error) if by_url && !closed(&error) => error,
            Err(error) => return Err(error),
        };
        crate::log!("issue {input} read without its title: {error:#}");
        let checkout = daemon
            .repositories()
            .repository(crate::repository::Selector::from(repository.clone()))
            .await?
            .path;
        let (_, url) = daemon.items().issue_forge(&checkout, input).await?;
        Ok(StartIssue {
            url,
            title: None,
            labels: Vec::new(),
            claim: Claim::Sole,
        })
    }
}

/// Keeps a workspace's Git profile in `profile`. Also returns the PR a
/// workspace links once it is ready, and the name of the space: the one the
/// launch `named`, or for a workspace on a PR, the title its placement
/// read.
fn placed_home(
    placed: PlacedHome,
    named: Option<SpaceName>,
    profile: &mut Option<String>,
) -> (Home<'_>, Option<ItemInput>, Option<SpaceName>) {
    let (repository, opening) = match placed {
        PlacedHome::Chat(home) => return (home, None, named),
        PlacedHome::Workspace(repository, opening) => (repository, opening),
    };
    let crate::start_plan::Opening {
        start,
        base,
        path,
        git_profile,
        mut options,
        pr,
        files,
    } = opening;
    *profile = git_profile;
    let name = options.name.take();
    let new = NewWorkspace {
        git_profile: profile.as_deref(),
        path,
        options,
        files,
        ..Default::default()
    };
    let opening = Opening {
        start,
        base,
        new,
        parent: None,
    };
    (
        Home::Opening(repository.into(), Box::new(opening)),
        pr,
        name,
    )
}

pub(super) fn agent_request(
    launch: &Launch,
    mode: &ModeName,
    source: LaunchSource,
) -> LaunchRequest {
    LaunchRequest {
        mode: Some(mode.clone()),
        narrowing: launch.permissions,
        model: launch.model.clone(),
        args: launch.task.clone(),
        prompt: launch.prompt.clone(),
        run: launches::run::settled_run(launch).cloned(),
        fork: launch.fork.clone(),
        env: launch.env.clone(),
        now: launch.now,
        here: launch.here,
        replace: launch.replace,
        source: Some(source),
        pooled: launch.pooled.as_ref().map(|pooled| pooled.role),
        ..LaunchRequest::new(launch.agent.clone())
    }
}

pub fn closed(error: &anyhow::Error) -> bool {
    (error.chain()).any(|cause| cause.is::<shoal_forge::items::issue::ClosedIssue>())
}

#[cfg(test)]
mod tests;
