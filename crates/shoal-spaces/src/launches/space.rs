use crate::Spaces;
use crate::daemon::Daemon;
use crate::daemon::OpenIssue;
use crate::scope::Requester;
use shoal_daemon_base::blockers::WorkerBlockers;
use std::sync::Arc;

use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{Launch, LaunchSource};
use shoal_protocol::links::issue::Claim;
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::protocol::Launched;
use shoal_protocol::space_names::SpaceName;

use super::{blockers::AgentWork, shape::Shape};
use crate::reads::StartReads;
use crate::{
    config::modes::{BuildOutputs, ModeName},
    forge::items::reference::ItemInput,
    protocol::operations::{LaunchRequest, WorkspaceStart},
    start_plan::Planned,
    {
        scope::{Caller, ScopeRefusal},
        starts::{
            Home, NewSpace, Opening, Preparing, SpaceStart, StartIssue, StartedSpace, Worktree,
        },
        workspace::NewWorkspace,
    },
};
use shoal_core::launches;

pub(super) struct Placement {
    pub repository: Option<RepositoryId>,
    pub worktree: Planned<PlacedWorktree>,
    pub outputs: BuildOutputs,
    pub issue: Option<StartIssue>,
}

pub(super) enum PlacedWorktree {
    Opening(Box<crate::start_plan::Opening>),
    Existing(WorktreeSelector),
}

impl Placement {
    pub(super) fn reopens(&self) -> bool {
        matches!(
            self.worktree.opened(),
            Some(PlacedWorktree::Opening(opening)) if matches!(opening.start, WorkspaceStart::Workspace(_))
        )
    }
}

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

pub(super) struct Follows {
    pub agent: Option<LaunchRequest>,
    pub blockers: WorkerBlockers,
    pub unfollowed: bool,
}

pub(super) enum Placed {
    New(Box<Placement>),
    Worker(Box<Launch>),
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
        let placed = self.place_space(&**daemon, &launch, &shape, caller);
        let mut placement = match placed.await? {
            Placed::New(placement) => *placement,
            Placed::Worker(worker) => {
                return self
                    .launch_worker(daemon, *worker, shape, source, caller)
                    .await;
            }
        };
        if let (Some(repo), Some(issue)) = (&placement.repository, &mut placement.issue) {
            issue.assign = shape.implements(&**daemon, repo).await?;
        }
        let follows = self.agent_follows(&**daemon, &launch, (&shape, source), &placement, caller);
        let follows = follows.await?;
        let started = self.start_placed(daemon, launch, placement, follows, caller);
        Ok(started.await?.launched())
    }

    async fn agent_follows(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        (shape, source): (&Shape, LaunchSource),
        placement: &Placement,
        caller: &Caller,
    ) -> Result<Follows> {
        let work = AgentWork::on(placement.repository.as_ref(), placement.issue.as_ref());
        Ok(Follows {
            agent: Some(agent_request(launch, &shape.mode, source)),
            blockers: self.launch_blockers(daemon, launch, work, caller).await?,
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
        if !caller.controls_every_space() {
            ScopeRefusal::of(self.confine_launch(&**daemon, caller, &mut start).await)?;
        }
        self.gates.admit()?;
        self.start_space(daemon, start, caller).await
    }

    async fn launch_start<'a>(
        &self,
        daemon: &dyn Daemon,
        launch: Launch,
        Placement {
            repository,
            worktree,
            outputs,
            issue,
        }: Placement,
        Follows {
            agent,
            blockers,
            unfollowed,
        }: Follows,
        profile: &'a mut Option<String>,
    ) -> Result<SpaceStart<'a>> {
        let opening = (repository, worktree, outputs);
        let (home, pr, name) = placed_home(opening, launch.name.clone(), profile);
        let issue = issue.map(|issue| StartIssue {
            claim: launch.claim,
            ..issue
        });
        let new = NewSpace {
            labels: launch.labels.clone(),
            name,
            parent: self.parent_space_id(daemon, launch.parent.as_ref()).await?,
            priority: launch.priority,
            disposable: launch.disposable,
            pooled: launch.pooled.clone(),
            reads: StartReads::of(&launch),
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

    async fn confine_launch(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        start: &mut SpaceStart<'_>,
    ) -> Result<()> {
        let Some(Worktree::Opening(opening)) = start.home.worktree.opened_mut() else {
            return Ok(());
        };
        daemon
            .coordination()
            .confine_workspace_source(daemon.coordination_daemon(), caller, &mut opening.start)
            .await
    }

    /// An issue it cannot read is taken by the URL its number has in the
    /// repository where the place takes an unread issue `by_url`, which the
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
            assign: true,
            claim: Claim::Sole,
        })
    }
}

fn placed_home(
    (repository, worktree, outputs): (Option<RepositoryId>, Planned<PlacedWorktree>, BuildOutputs),
    named: Option<SpaceName>,
    profile: &mut Option<String>,
) -> (Home<'_>, Option<ItemInput>, Option<SpaceName>) {
    let plain = |repository, worktree| {
        let home = Home {
            repository,
            worktree,
        };
        (home, None, named)
    };
    let opening = match worktree {
        Planned::Opens(PlacedWorktree::Opening(opening)) => *opening,
        Planned::Opens(PlacedWorktree::Existing(worktree)) => {
            return plain(repository, Planned::Opens(Worktree::Existing(worktree)));
        }
        Planned::Left { base } => return plain(repository, Planned::Left { base }),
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
        outputs,
        ..Default::default()
    };
    let opening = Opening {
        start,
        base,
        new,
        parent: shoal_ids::space_ids::SpaceId::root(),
    };
    let home = Home {
        repository,
        worktree: Planned::Opens(Worktree::Opening(Box::new(opening))),
    };
    (home, pr, name)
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
        agent_settings: launch.agent_settings.clone(),
        ..LaunchRequest::new(launch.agent.clone())
    }
}

pub fn closed(error: &anyhow::Error) -> bool {
    (error.chain()).any(|cause| cause.is::<shoal_forge::items::issue::ClosedIssue>())
}

#[cfg(test)]
mod tests;
