//! A placed launch stays here where its arguments need a repository this
//! machine has not registered or that has no origin, since placement never
//! clones one, and when the hub cannot be asked. See `docs/design/hub.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result};
use shoal_core::launches;
use shoal_ids::{member_ids::MemberId, repository_ids::RepositoryId};
use shoal_protocol::hub::placement::{Decision, Placing, Unplaced};
use shoal_protocol::launches::{Launch, LaunchSource};
use shoal_protocol::placement::snapshot::{AgentStart, CallerOnly, Lifetime, Request};
use shoal_protocol::protocol::{Launched, PooledLaunch};

use super::destination::{Destination, Machine};
use super::pooling::{self, PoolPlan, Pooling};
use crate::{
    log,
    refusal::{Reason, Refusal},
    scope::Caller,
};

pub(super) enum Placed {
    Elsewhere(Launched),
    Pooled(Box<PooledLaunch>),
    Here(PlacedHere),
}

#[derive(Default)]
pub(super) struct PlacedHere {
    decision: Option<Decision>,
    warning: Option<String>,
}

impl PlacedHere {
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
    /// A launch placed on a machine that is no longer connected, or whose call
    /// this machine never sent, never reached that machine, so it starts here
    /// as before its placement, saying why. Any other failure there fails it,
    /// since that machine may have started it.
    pub(super) async fn launch_where_placed(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        source: &LaunchSource,
        caller: &Caller,
    ) -> Result<Placed> {
        let unplaced = launch.clone();
        let decision = match self.launch_destination(daemon, launch, caller).await? {
            Destination::Fixed(Machine::Here) => {
                launch.machine = None;
                None
            }
            Destination::Fixed(Machine::Elsewhere(machine)) => {
                super::destination::fix_on(launch, &machine);
                None
            }
            Destination::Fixed(Machine::Pool) => {
                return self
                    .launch_after_copied(daemon, launch, source, caller)
                    .await;
            }
            Destination::Placed => match self.place_launch(daemon, launch, source, caller).await? {
                Routed::Machine(decision) => decision,
                Routed::Pool(pool, plan) => {
                    return self
                        .launch_in_pool(daemon, (pool, plan), launch, caller)
                        .await;
                }
            },
        };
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

    async fn launch_in_pool(
        &self,
        daemon: &dyn Daemon,
        (pool, plan): (Unplaced, Box<PoolPlan>),
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Placed> {
        Ok(match self.pool_start(daemon, plan, launch, caller).await? {
            Pooling::Pooled(mut pooled) => {
                pooled.placement = Some(pool);
                Placed::Pooled(pooled)
            }
            Pooling::Here(warning) => Placed::Here(PlacedHere {
                decision: None,
                warning: Some(warning),
            }),
        })
    }

    /// The launch fits no machine until one claims the copied space, and then
    /// only that one.
    async fn launch_after_copied(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        source: &LaunchSource,
        caller: &Caller,
    ) -> Result<Placed> {
        let this = (daemon.machines().this_machine().await?)
            .context("a copy of a space in the hub's pool needs this machine to be joined to it")?;
        let request = (self.placement_request(daemon, launch, caller, &this.id)).await?;
        let request = request.with_context(|| {
            "a copy of a space in the hub's pool starts in a repository whose origin every machine clones"
        })?;
        let plan = self.pool_plan(daemon, (launch, source), request, caller);
        let plan = plan.await?.with_context(|| {
            "a copy of a space in the hub's pool starts in a repository whose origin every machine clones"
        })?;
        let pool = Unplaced::default();
        (self.launch_in_pool(daemon, (pool, Box::new(plan)), launch, caller)).await
    }

    async fn reaches_named_machine(&self, daemon: &dyn Daemon, launch: &Launch) -> Result<bool> {
        let machine = self.machine_elsewhere(daemon, launch).await?;
        Ok(machine.is_some_and(|machine| machine.connected))
    }

    async fn place_launch(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        source: &LaunchSource,
        caller: &Caller,
    ) -> Result<Routed> {
        let Some(this) = daemon.machines().this_machine().await? else {
            return Ok(Routed::Machine(None));
        };
        let request = (self.placement_request(daemon, launch, caller, &this.id)).await;
        let request = match request {
            Ok(Some(request)) => request,
            Ok(None) => return Ok(Routed::Machine(None)),
            Err(error) => {
                log_unplaced(&error);
                return Ok(Routed::Machine(None));
            }
        };
        let decision = match placed(daemon, request.clone(), pooling::poolable(launch)).await {
            Some(Placing::Pool(pool)) => {
                let plan =
                    (self.pool_plan(daemon, (launch, source), request.clone(), caller)).await?;
                match plan {
                    Some(plan) => return Ok(Routed::Pool(pool, Box::new(plan))),
                    // The pool cannot start it, so it goes where placement
                    // puts it.
                    None => placed_on_machine(daemon, request).await,
                }
            }
            Some(Placing::Machine(decision)) => Some(decision),
            None => None,
        };
        let elsewhere = (decision.as_ref()).filter(|decision| decision.machine != this.id);
        if let Some(decision) = elsewhere {
            launch.machine = Some(decision.machine.to_string());
            // That machine starts the agent detached, through its queue
            // unless the caller's `now` skips it as it would here.
            launch.here = false;
        }
        Ok(Routed::Machine(decision))
    }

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

    /// A repository without an origin matches none, so the start goes as one
    /// without a repository.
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

    /// None for space 0, which no machine's hub listing names, or for a space
    /// that waits in the hub's pool.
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

enum PlacedIn {
    Here,
    Outside,
    Repository {
        id: Option<RepositoryId>,
        origin: String,
    },
}

fn without_repository(launch: &Launch) -> Result<PlacedIn> {
    Ok(match launches::fit::requires_repository(launch)? {
        true => PlacedIn::Here,
        false => PlacedIn::Outside,
    })
}

fn dropped_out(machine: &str) -> anyhow::Error {
    let message = format!("machine {machine} dropped out before the start reached it");
    Refusal::new(Reason::DroppedOut, message).into()
}

enum Routed {
    Machine(Option<Decision>),
    Pool(Unplaced, Box<PoolPlan>),
}

async fn placed(daemon: &dyn Daemon, request: Request, poolable: bool) -> Option<Placing> {
    match daemon.machines().place_start(request, poolable).await {
        Ok(placing) => {
            if let Some(placing) = &placing {
                log_missing_agents(placing);
            }
            placing
        }
        Err(error) => {
            log_unplaced(&error);
            None
        }
    }
}

async fn placed_on_machine(daemon: &dyn Daemon, request: Request) -> Option<Decision> {
    match placed(daemon, request, false).await {
        Some(Placing::Machine(decision)) => Some(decision),
        _ => None,
    }
}

fn log_unplaced(error: &anyhow::Error) {
    log!("could not place a start among the hub's machines, so it starts here: {error:#}");
}

/// Each skipped machine's user has to install the agent.
fn log_missing_agents(placing: &Placing) {
    let missing: Vec<(&str, String)> = match placing {
        Placing::Machine(decision) => decision.missing_agents().collect(),
        Placing::Pool(pool) => pool.missing_agents().collect(),
    };
    for (machine, why) in missing {
        log!("the hub skipped machine {machine} for a start: {why}");
    }
}

/// A copy or a fork may still go to another machine, which receives the files
/// and the session the launch carries.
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

pub fn lifetime(disposable: bool) -> Lifetime {
    match disposable {
        true => Lifetime::Disposable,
        false => Lifetime::Lasting,
    }
}

#[cfg(test)]
mod tests;
