//! Sending a launch to the machine its [destination](super::destination)
//! names, or that the hub's placement policy chooses where no fact fixes
//! one. A placed launch stays here where its arguments need a repository
//! this machine has not registered or that has no origin, since placement
//! never clones one, and when the hub cannot be asked. See
//! `docs/design/hub.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_core::launches;
use shoal_ids::{member_ids::MemberId, repository_ids::RepositoryId};
use shoal_protocol::hub::placement::Decision;
use shoal_protocol::launches::{Launch, LaunchSource};
use shoal_protocol::placement::snapshot::{AgentStart, CallerOnly, Lifetime, Request};
use shoal_protocol::protocol::{Launched, PooledLaunch};

use super::destination::{Destination, Machine};
use super::pooling::{PoolPlan, Pooling};
use crate::{
    log,
    refusal::{Reason, Refusal},
    scope::Caller,
};

pub(super) enum Placed {
    Elsewhere(Launched),
    /// It waits in the hub's pool, which keeps its only record.
    Pooled(Box<PooledLaunch>),
    Here(PlacedHere),
}

/// The hub's decision, and why the launch starts here where the hub placed
/// it elsewhere or in its pool.
#[derive(Default)]
pub(super) struct PlacedHere {
    decision: Option<Decision>,
    warning: Option<String>,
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
        source: &LaunchSource,
        caller: &Caller,
    ) -> Result<Placed> {
        let unplaced = launch.clone();
        let (decision, pool) = match self.launch_destination(daemon, launch, caller).await? {
            Destination::Fixed(Machine::Here) => {
                launch.machine = None;
                (None, None)
            }
            Destination::Fixed(Machine::Elsewhere(machine)) => {
                super::destination::fix_on(launch, &machine);
                (None, None)
            }
            Destination::Placed => self.place_launch(daemon, launch, source, caller).await?,
        };
        if let Some(plan) = pool {
            return match self.pool_start(daemon, plan, launch, caller).await? {
                Pooling::Pooled(mut pooled) => {
                    pooled.placement = decision;
                    Ok(Placed::Pooled(pooled))
                }
                Pooling::Here(warning) => Ok(Placed::Here(PlacedHere {
                    decision: None,
                    warning: Some(warning),
                })),
            };
        }
        let placed_elsewhere = unplaced.machine.is_none() && launch.machine.is_some();
        if placed_elsewhere && !self.reaches_named_machine(daemon, launch).await? {
            *launch = unplaced;
            let why = "it is no longer connected";
            return Ok(Placed::Here(PlacedHere::instead(decision, why)));
        }
        match self.launch_on_machine(daemon, launch, source, caller).await {
            Ok(Some(mut launched)) => {
                launched.placement = decision;
                Ok(Placed::Elsewhere(launched))
            }
            Ok(None) => Ok(Placed::Here(PlacedHere {
                decision,
                warning: None,
            })),
            // One its caller named, as its settling placed it, never left.
            Err(error) if unplaced.machine.is_some() && daemon.relay().never_sent(&error) => {
                Err(dropped_out(unplaced.machine.as_deref().unwrap_or_default()))
            }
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
        source: &LaunchSource,
        caller: &Caller,
    ) -> Result<(Option<Decision>, Option<Box<PoolPlan>>)> {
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
            let plan = (self.pool_plan(daemon, (launch, source), request, caller)).await?;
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
    pub(in crate::launches) async fn placement_request(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: &Caller,
        this: &MemberId,
    ) -> Result<Option<Request>> {
        self.select_launch_spaces(daemon, launch).await?;
        let (repository, origin) = match self.placed_repository(daemon, launch, caller).await? {
            PlacedIn::Here => return Ok(None),
            PlacedIn::Outside => (None, None),
            PlacedIn::Repository { id, origin } => (id, Some(origin)),
        };
        // This machine registers no repository of an origin only other
        // machines have.
        let origin_elsewhere = repository.is_none() && origin.is_some();
        let agent = self.agent_start(daemon, launch, caller, repository.as_ref());
        Ok(Some(Request {
            origin,
            base: launch.base.clone(),
            agent: Some(agent.await?),
            lifetime: lifetime(launch.disposable),
            caller: this.clone(),
            parent: self.parent_machine(daemon, launch, caller, this).await?,
            skipped: Vec::new(),
            origin_elsewhere,
            caller_only: caller_only(launch),
        }))
    }

    /// What it names of its agent, with the labels of the issue or PR it
    /// starts on, read in `repository`, where it names no mode.
    async fn agent_start(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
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

    /// The repository it finds here, which machines match by its origin,
    /// else the one only other machines register that it names. One
    /// without an origin matches none, so the start goes as one without a
    /// repository.
    async fn placed_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<PlacedIn> {
        if let Some(url) = self.origin_elsewhere(daemon, launch, caller).await? {
            let origin = shoal_protocol::repository::url_key(&url);
            return Ok(PlacedIn::Repository { id: None, origin });
        }
        let found = self.found_repository(daemon, launch, caller).await?;
        let url = match &found {
            Some(repository) => shoal_git::origins().source_url(&repository.source).await?,
            None => None,
        };
        Ok(match (found, url) {
            (Some(repository), Some(url)) => PlacedIn::Repository {
                id: Some(repository.id),
                origin: shoal_protocol::repository::url_key(&url),
            },
            _ => without_repository(launch)?,
        })
    }

    /// Its own when it names none. `this` machine where it holds that space,
    /// and none for space 0, which no machine's hub listing names, or for a
    /// space that waits in the hub's pool.
    async fn parent_machine(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
        this: &MemberId,
    ) -> Result<Option<MemberId>> {
        let mut parent = launch.parent.clone();
        daemon
            .coordination()
            .parent_below(daemon.coordination_daemon(), caller, &mut parent)
            .await?;
        let Some(parent) = parent else {
            return Ok(None);
        };
        if self.holds_space(&parent).await? {
            return Ok(Some(this.clone()));
        }
        let elsewhere = daemon.hub().machine_of(&parent).await?;
        // A pooled parent runs on no machine yet, so it draws its child
        // to none.
        let running = elsewhere.filter(|(_, listed)| !listed.space.pooled);
        Ok(running.map(|(machine, _)| machine.id))
    }
}

/// The repository a placed start goes to.
enum PlacedIn {
    /// None, so the start stays here: its arguments need a repository with
    /// an origin, which this machine has not registered.
    Here,
    /// None, for the modes that start without one.
    Outside,
    /// The repository machines match by `origin`, which this machine
    /// registers as `id`, if it does.
    Repository {
        id: Option<RepositoryId>,
        origin: String,
    },
}

/// Where a start that brings no repository with an origin goes: here where
/// its arguments need one, else among the machines, in a mode without one.
fn without_repository(launch: &Launch) -> Result<PlacedIn> {
    Ok(match launches::fit::requires_repository(launch)? {
        true => PlacedIn::Here,
        false => PlacedIn::Outside,
    })
}

/// The refusal of a start whose `machine` dropped out before the start
/// reached it.
fn dropped_out(machine: &str) -> anyhow::Error {
    let message = format!("machine {machine} dropped out before the start reached it");
    Refusal::new(Reason::DroppedOut, message).into()
}

/// Record why each machine `decision` skipped could not launch the start's
/// agent, since that machine's user has to install it.
fn log_missing_agents(decision: &Decision) {
    for (machine, why) in decision.missing_agents() {
        log!("the hub skipped machine {machine} for a start: {why}");
    }
}

/// What `launch` uses that exists only on its caller's machine. A copy or a
/// fork may still go to another machine, which receives the files and the
/// session the launch carries.
pub(super) fn caller_only(launch: &Launch) -> Vec<CallerOnly> {
    let copies = launch.copy.is_some() || launch.checkpoint.is_some();
    let forks = launch.fork.is_some() || launch.fork_from.is_some();
    [
        (copies, CallerOnly::Worktree),
        (forks, CallerOnly::Fork),
        (launch.base.is_some(), CallerOnly::Base),
        (!launch.reads.is_empty(), CallerOnly::Reads),
    ]
    .into_iter()
    .filter_map(|(uses, what)| uses.then_some(what))
    .collect()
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
