//! Placing a launch that names no machine on a machine of the hub. A launch
//! stays here when it needs this machine (an agent its caller runs only
//! here, an existing workspace, one it would reopen, a copy, a fork, a
//! worktree path, a repository setup, blockers, or arguments that need a
//! repository this machine has not registered or that has no origin, since
//! placement never clones one), and when the hub cannot be asked. A launch that waits for spaces of
//! another machine goes there instead. See `docs/design/hub.md`.
mod blocking;

use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_core::launches;
use shoal_ids::{member_ids::MemberId, repository_ids::RepositoryId};
use shoal_protocol::hub::placement::Decision;
use shoal_protocol::launches::Launch;
use shoal_protocol::protocol::Launched;
use shoal_schedule::placement::snapshot::{AgentStart, Lifetime, Request};

use super::pooling::PoolPlan;
use crate::{
    model::SpaceKind,
    {
        log,
        scope::{Caller, Requester},
    },
};

pub(super) enum Placed {
    Elsewhere(Launched),
    Here(PlacedHere),
}

/// The hub's decision, why the launch starts here where the hub placed it
/// elsewhere, and the plan of a start that waits in the hub's pool.
#[derive(Default)]
pub(super) struct PlacedHere {
    decision: Option<Decision>,
    warning: Option<String>,
    pub(super) pool: Option<Box<PoolPlan>>,
}

impl PlacedHere {
    /// The launch never reached the machine `decision` placed it on, as
    /// `why` says, which the daemon's log records.
    fn instead(decision: Option<Decision>, why: &str) -> Self {
        let name = (decision.as_ref()).map_or_else(String::new, |decision| decision.name.clone());
        let warning = format!(
            "the start never reached machine {name}, where the hub placed it, so it starts on this machine: {why}"
        );
        log!("{warning}");
        Self {
            decision,
            warning: Some(warning),
            pool: None,
        }
    }

    pub(super) fn report(self, launched: &mut Launched) {
        launched.placement = self.decision;
        launched.warnings.extend(self.warning);
    }
}

impl Spaces {
    /// Otherwise reports its placement as it starts here. A launch placed on
    /// a machine that is no longer connected, or whose call this machine
    /// never sent, never reached that machine, so it starts here as before
    /// its placement, saying why. Any other failure there fails it, since
    /// that machine may have started it.
    pub(super) async fn launch_where_placed(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: Option<&Caller>,
    ) -> Result<Placed> {
        let unplaced = launch.clone();
        self.follow_blockers(daemon, launch, caller).await?;
        let (decision, pool) = self.place_launch(daemon, launch, caller).await?;
        if pool.is_some() {
            launch.pooled = Some(super::pooling::waiting());
            // Its agent starts detached, on whichever machine claims it.
            launch.here = false;
            let here = PlacedHere {
                decision,
                warning: None,
                pool,
            };
            return Ok(Placed::Here(here));
        }
        let placed_elsewhere = unplaced.machine.is_none() && launch.machine.is_some();
        if placed_elsewhere && !self.reaches_named_machine(daemon, launch).await? {
            *launch = unplaced;
            let why = "it is no longer connected";
            return Ok(Placed::Here(PlacedHere::instead(decision, why)));
        }
        match self.launch_on_machine(daemon, launch, caller).await {
            Ok(Some(mut launched)) => {
                launched.placement = decision;
                Ok(Placed::Elsewhere(launched))
            }
            Ok(None) => Ok(Placed::Here(PlacedHere {
                decision,
                warning: None,
                pool: None,
            })),
            Err(error) if placed_elsewhere && daemon.relay().never_sent(&error) => {
                *launch = unplaced;
                let why = format!("{error:#}");
                Ok(Placed::Here(PlacedHere::instead(decision, &why)))
            }
            Err(error) => Err(error),
        }
    }

    async fn reaches_named_machine(&self, daemon: &dyn Daemon, launch: &Launch) -> Result<bool> {
        let machine = self.machine_elsewhere(daemon, launch).await?;
        Ok(machine.is_some_and(|machine| machine.connected))
    }

    /// Names the machine in `launch` and returns the hub's decision, with
    /// the plan of a start that waits in the hub's pool instead, which
    /// stays here meanwhile. None for a launch that is not placed.
    async fn place_launch(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: Option<&Caller>,
    ) -> Result<(Option<Decision>, Option<Box<PoolPlan>>)> {
        if !placeable(launch, caller) {
            return Ok((None, None));
        }
        let Some(this) = daemon.machines().this_machine().await? else {
            return Ok((None, None));
        };
        let placed = async {
            let Some(request) = self
                .placement_request(daemon, launch, caller, &this.id)
                .await?
            else {
                return anyhow::Ok((None, None));
            };
            let decision = daemon.machines().place_start(request.clone()).await?;
            Ok((decision, Some(request)))
        };
        let (decision, request) = match placed.await {
            Ok(placed) => placed,
            Err(error) => {
                log!(
                    "could not place a start among the hub's machines, so it starts here: {error:#}"
                );
                return Ok((None, None));
            }
        };
        if let Some(decision) = &decision {
            log_missing_agents(decision);
        }
        let waits = decision.as_ref().is_some_and(|decision| decision.waits);
        if let (true, Some(request)) = (waits, request) {
            let plan = self.pool_plan(daemon, launch, request, caller).await?;
            if plan.is_some() {
                return Ok((decision, plan.map(Box::new)));
            }
        }
        let elsewhere = decision
            .as_ref()
            .filter(|decision| decision.machine != this.id);
        if let Some(decision) = elsewhere {
            launch.machine = Some(decision.machine.to_string());
            // That machine starts the agent detached, through its queue
            // unless the caller's `now` skips it as it would here.
            launch.here = false;
        }
        Ok((decision, None))
    }

    /// Made on the machine `this`, of what the start names whatever machine
    /// it goes to. None where it starts here whatever the policy.
    async fn placement_request(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: Option<&Caller>,
        this: &MemberId,
    ) -> Result<Option<Request>> {
        self.select_launch_spaces(daemon, launch).await?;
        // A workspace it would reopen is this machine's, so this machine's
        // modes decide whether it starts one.
        let shape = self.launch_shape(daemon, launch, caller).await?;
        if shape.kind == SpaceKind::Workspace
            && self.opens_workspace_here(daemon, launch, caller).await
        {
            return Ok(None);
        }
        let (repository, origin) = match self.placed_repository(daemon, launch, caller).await? {
            PlacedIn::Here => return Ok(None),
            PlacedIn::Outside => (None, None),
            PlacedIn::Repository { id, origin } => (Some(id), Some(origin)),
        };
        let agent = self.agent_start(daemon, launch, caller, repository.as_ref());
        Ok(Some(Request {
            origin,
            base: launch.base.clone(),
            agent: Some(agent.await?),
            lifetime: lifetime(launch.disposable),
            caller: this.clone(),
            parent: self.parent_machine(daemon, launch, caller, this).await?,
        }))
    }

    /// What it names of its agent, with the labels of the issue or PR it
    /// starts on, read in `repository`, where it names no mode.
    async fn agent_start(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: Option<&Caller>,
        repository: Option<&RepositoryId>,
    ) -> Result<AgentStart> {
        let labels = match (&launch.mode, repository) {
            (None, Some(repository)) => self
                .launch_item_labels(daemon, launch, repository, caller)
                .await?
                .map(|(_, labels)| labels),
            _ => None,
        };
        Ok(AgentStart {
            agent: (launch.agent.as_ref()).map(|agent| agent.name().to_owned()),
            mode: launch.mode.as_ref().map(ToString::to_string),
            labels: labels.unwrap_or_default(),
            fit: launches::fit::fit(launch)?.into(),
        })
    }

    /// The one on the branch it names, or the one its issue's earlier work
    /// left, which it reopens. One that check refuses stays here too, where
    /// its start says why.
    async fn opens_workspace_here(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: Option<&Caller>,
    ) -> bool {
        let opened = self.check_workspace_creation(daemon, launch, caller).await;
        !matches!(opened, Ok(None))
    }

    /// The repository it finds here, which machines match by its origin.
    /// One without an origin matches none, so the start goes as one
    /// without a repository.
    async fn placed_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: Option<&Caller>,
    ) -> Result<PlacedIn> {
        let found = self.found_repository(daemon, launch, caller).await?;
        let url = match &found {
            Some(repository) => {
                crate::repository::remote_url_from_source(&repository.source).await?
            }
            None => None,
        };
        Ok(match (found, url) {
            (Some(repository), Some(url)) => PlacedIn::Repository {
                id: repository.id,
                origin: shoal_protocol::repository::url_key(&url),
            },
            _ => without_repository(launch)?,
        })
    }

    /// Its own when it names none. `this` machine where it holds that space.
    async fn parent_machine(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: Option<&Caller>,
        this: &MemberId,
    ) -> Result<Option<MemberId>> {
        let mut parent = launch.parent.clone();
        if let Some(caller) = caller {
            daemon
                .coordination()
                .parent_below(daemon.coordination_daemon(), caller, &mut parent)
                .await?;
        }
        let Some(parent) = parent else {
            return Ok(None);
        };
        if self.holds_space(&parent).await? {
            return Ok(Some(this.clone()));
        }
        let elsewhere = daemon.hub().machine_of(&parent).await?;
        Ok(elsewhere.map(|(machine, _)| machine.id))
    }
}

/// The repository a placed start goes to.
enum PlacedIn {
    /// None, so the start stays here: its arguments need a repository with
    /// an origin, which this machine has not registered.
    Here,
    /// None, for the modes that start without one.
    Outside,
    /// The registered repository `id`, which machines match by `origin`.
    Repository { id: RepositoryId, origin: String },
}

/// Where a start that brings no repository with an origin goes: here where
/// its arguments need one, else among the machines, in a mode without one.
fn without_repository(launch: &Launch) -> Result<PlacedIn> {
    Ok(match launches::fit::requires_repository(launch)? {
        true => PlacedIn::Here,
        false => PlacedIn::Outside,
    })
}

/// Record why each machine `decision` skipped could not launch the start's
/// agent, since that machine's user has to install it.
fn log_missing_agents(decision: &Decision) {
    for (machine, why) in decision.missing_agents() {
        log!("the hub skipped machine {machine} for a start: {why}");
    }
}

/// It names no machine and needs nothing of this machine's, as blockers,
/// which wait on its spaces and queue entries, do. Nor does a caller that
/// runs its agent here: the user's terminal attaches to one on another
/// machine, which a space's process cannot.
pub fn placeable(launch: &Launch, caller: Option<&Caller>) -> bool {
    launch.machine.is_none()
        && launch.forwarded.is_none()
        && !launch.needs_this_machine
        && (!launch.here || caller.attaches_elsewhere())
        && launch.in_workspace.is_none()
        && launch.copy.is_none()
        && launch.carried_copy.is_none()
        && launch.fork.is_none()
        && launch.path.is_none()
        && launch.setup.is_none()
        && launch.blockers.is_empty()
}

/// Disposable for a workspace that `disposable` marks, whose every removal
/// deletes it.
pub fn lifetime(disposable: bool) -> Lifetime {
    match disposable {
        true => Lifetime::Disposable,
        false => Lifetime::Lasting,
    }
}

#[cfg(test)]
mod tests;
