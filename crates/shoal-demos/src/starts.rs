mod changes;
mod choice;
mod clock;
mod decide;
mod driver;
mod follow_ups;
mod provide;
pub(crate) mod records;

use shoal_protocol::agent_ends::EndCause;
use shoal_selectors::Selector;
use std::collections::BTreeMap;

use anyhow::{Result, bail};
use shoal_daemon_base::allocation::Allocation;
use shoal_daemon_base::callers::{Caller, Requester as _};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Launch, Running, Start as Asked, Unplaced};
use shoal_protocol::model::Space;
use shoal_protocol::sessions::Origin;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::Write;

use crate::{
    Demos,
    daemon::{Daemon, Placement},
    log,
    time::UnixTime,
};
use changes::Changes;
pub use changes::Client;
use choice::Chosen;
pub(crate) use clock::StartClock;
pub(crate) use decide::Reach;
use decide::{Effect, Failure, Replacement};
use provide::Provider;
pub(crate) use records::Step;
use records::{Placed, Start, State};

impl Demos {
    /// Once `client` hangs up, the request ends at its next wait. A step that
    /// changes something finishes first, so the caller runs this apart from
    /// the request.
    pub async fn start(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        asked: Asked,
        client: Client,
    ) -> Result<Allocation<Box<Running>>> {
        let space = daemon.spaces().space(selector).await?;
        ensure_starts_demos(&space)?;
        if !self.started(daemon, &space.id, &asked.launch).await? {
            let settings = daemon.settings().space_settings(&space).await?;
            let chosen = choice::chosen(&settings.demos, &asked)?;
            loop {
                (self.replace_running(daemon, &space.id, &chosen.name, &asked.launch, &client))
                    .await?;
                let provider = Provider {
                    daemon,
                    caller,
                    gates: &self.gates,
                    workspace: &space.id,
                    client: client.clone(),
                };
                let environment = match provider.provide(&chosen, asked.queue).await? {
                    Allocation::Granted(environment) => environment,
                    Allocation::Busy(message) => return Ok(Allocation::Busy(message)),
                    Allocation::Approval(request) => return Ok(Allocation::Approval(request)),
                };
                let placed = placed((caller, &self.inherited), &chosen, &asked, environment);
                if self.begin(daemon, &space.id, placed).await? != Begun::NameTaken {
                    break;
                }
            }
        }
        let demo = self
            .outcome(daemon, &space.id, &asked.launch, client)
            .await?;
        Ok(Allocation::Granted(demo))
    }

    pub async fn fail_start(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        launch: String,
        error: String,
    ) -> Result<()> {
        let workspace = daemon.spaces().select_space_id(selector).await?;
        let Some(start) = self.find(&launch) else {
            return Ok(());
        };
        if start.workspace != workspace {
            return Ok(());
        }
        let error = format!("demo {} did not start: {error}", start.name);
        self.fail(&launch, Step::Placing, error).await
    }

    pub async fn record_place(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        launch: String,
        place: Origin,
    ) -> Result<()> {
        let workspace = daemon.spaces().select_space_id(selector).await?;
        (self.store)
            .write(move |tx| match records::find(&tx.state(), &launch) {
                Some(start) if start.workspace == workspace => {
                    records::placed_in(tx, &launch, place)
                }
                Some(_) | None => Ok(()),
            })
            .await
    }

    /// Call this before the execution's record goes.
    pub async fn execution_ending(&self, daemon: &dyn Daemon, execution: &ExecutionId) {
        if let Err(error) = self.fail_unrun(daemon, execution).await {
            log!("demo of execution {execution}: {error:#}");
        }
    }

    async fn fail_unrun(&self, daemon: &dyn Daemon, execution: &ExecutionId) -> Result<()> {
        let Some(launch) = self.unrun_launch(execution) else {
            return Ok(());
        };
        let screen = daemon
            .hosts()
            .demo_screen(&launch)
            .await
            .unwrap_or_default();
        let error = Failure::NotStarted.message(&launch.name, &screen);
        self.fail(&launch.id, Step::Placing, error).await
    }

    pub async fn fail_start_of(&self, execution: &ExecutionId, error: String) -> Result<()> {
        let Some(launch) = self.unrun_launch(execution) else {
            return Ok(());
        };
        let error = format!("demo {} did not start: {error}", launch.name);
        self.fail(&launch.id, Step::Placing, error).await
    }

    fn unrun_launch(&self, execution: &ExecutionId) -> Option<Launch> {
        crate::records::unrun_launch(&self.store.state(), execution)
    }

    /// A demo releases what it leased, such as the workspace's simulator,
    /// only as it ends.
    async fn replace_running(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
        name: &str,
        launch: &str,
        client: &Client,
    ) -> Result<()> {
        let interest = crate::records::name_interest(workspace, name);
        let mut changes = Changes::of(self, interest, client.clone());
        let mut asked: Option<(ExecutionId, UnixTime)> = None;
        loop {
            let demos = self
                .list(daemon, Some(&SpaceSelector::id(workspace)))
                .await?;
            let running = (demos.iter())
                .find(|demo| demo.launch.name == name && demo.launch.id != launch)
                .map(|demo| &demo.execution_id);
            let stopping = asked.as_ref().map(|(execution, at)| (execution, *at));
            match decide::replacement(running, stopping, UnixTime::now()) {
                Replacement::Done => return Ok(()),
                Replacement::Stop(execution) => {
                    let _operation = self.gates.operation().await;
                    let cause = EndCause::DemoReplaced {
                        name: name.to_string(),
                    };
                    (self.stop_executions(daemon, vec![execution.clone()], cause)).await?;
                    asked = Some((execution, UnixTime::now()));
                }
                Replacement::Wait { until } => changes.wait_until(until).await?,
                Replacement::Fail => bail!(Failure::StillStopping.message(name, "")),
            }
        }
    }

    async fn started(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
        launch: &str,
    ) -> Result<bool> {
        if self.find(launch).is_some() {
            return Ok(true);
        }
        Ok(self.running(daemon, workspace, launch).await?.is_some())
    }

    /// Holds the operation guard from before the record until the effect
    /// starts.
    async fn begin(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
        placed: Placed,
    ) -> Result<Begun> {
        let _operation = self.gates.operation().await;
        let workspace = workspace.clone();
        let begun = (self.store)
            .write(move |tx| {
                let launch = placed.demo.id.clone();
                if records::find(&tx.state(), &launch).is_some() {
                    return Ok(Err(Begun::RecordedBefore));
                }
                let name = placed.demo.name.clone();
                let running = (crate::records::list(&tx.state(), Some(&workspace)).iter())
                    .any(|demo| demo.launch.name == name);
                let Some((state, effect)) = decide::begin(running) else {
                    return Ok(Err(Begun::NameTaken));
                };
                let now = UnixTime::now();
                if let Some(earlier) = records::claim(&tx.state(), &workspace, &name) {
                    let error = Failure::Superseded.message(&name, "");
                    records::fail(tx, &earlier.launch, earlier.state.step(), error, now)?;
                }
                let start = Start {
                    launch,
                    workspace,
                    name,
                    state,
                    changed_at: now,
                    placed,
                    place: None,
                };
                Ok(Ok(records::begin(tx, &start, effect)?))
            })
            .await?;
        match begun {
            Ok(follow_ups) => {
                self.follow_up(daemon, follow_ups).await;
                Ok(Begun::Recorded)
            }
            Err(begun) => Ok(begun),
        }
    }

    async fn outcome(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
        launch: &str,
        client: Client,
    ) -> Result<Box<Running>> {
        let mut changes = Changes::of(self, records::interest(launch), client);
        loop {
            let state = self.find(launch).map(|start| start.state);
            match state {
                Some(State::Placing) => changes.wait().await?,
                Some(State::Failed(error)) => bail!(error),
                // A start forgotten after it ran answers with its demo too.
                Some(State::Running) | None => {
                    return match self.running(daemon, workspace, launch).await? {
                        Some(demo) => Ok(Box::new(demo)),
                        None => bail!("the demo this start began no longer runs"),
                    };
                }
            }
        }
    }

    /// The caller holds the operation guard since before it recorded the
    /// transition.
    async fn apply(&self, daemon: &dyn Daemon, start: &Start, effect: Effect) {
        let applied = match effect {
            Effect::Place => {
                if let Err(error) = daemon.hosts().place_demo(placement(start)) {
                    let error = format!("demo {} did not start: {error:#}", start.name);
                    self.fail(&start.launch, Step::Placing, error).await
                } else {
                    Ok(())
                }
            }
            Effect::Announce => self.announce(daemon, start).await,
        };
        if let Err(error) = applied {
            log!("demo {}: {error:#}", start.name);
        }
    }

    async fn announce(&self, daemon: &dyn Daemon, start: &Start) -> Result<()> {
        let Some(tells) = &start.placed.tells else {
            return Ok(());
        };
        let Some(space) = daemon.spaces().find_space(&start.workspace).await? else {
            return Ok(());
        };
        let name = &start.name;
        let message = format!(
            "Demo {name} is running; open it with shoal demo open {name} --workspace {}",
            Selector::from(space.number)
        );
        daemon
            .alerts()
            .send_up(&Caller::of_space(tells.clone()), message)
            .await
    }

    /// Call this before asking the recorded demos to stop: a wrapper whose
    /// start ended is refused, and one recorded before is among those demos.
    pub(crate) async fn fail_stopped_starts(&self, reach: Reach) -> Result<()> {
        (self.store)
            .write(move |tx| fail_stopped(tx, &reach, UnixTime::now()))
            .await
    }

    async fn fail(&self, launch: &str, from: Step, error: String) -> Result<()> {
        let launch = launch.to_owned();
        (self.store)
            .write(move |tx| records::fail(tx, &launch, from, error, UnixTime::now()))
            .await
    }

    fn find(&self, launch: &str) -> Option<Start> {
        records::find(&self.store.state(), launch)
    }

    async fn running(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
        launch: &str,
    ) -> Result<Option<Running>> {
        let demos = self
            .list(daemon, Some(&SpaceSelector::id(workspace)))
            .await?;
        Ok(demos.into_iter().find(|demo| demo.launch.id == launch))
    }
}

/// Fail the starts within `reach` that a stop of its demos leaves without
/// a demo, which would otherwise run once the stop is over.
pub(crate) fn fail_stopped(tx: &Write<'_>, reach: &Reach, now: UnixTime) -> Result<()> {
    let state = tx.state();
    let demos = crate::records::list(&state, reach.workspace.as_ref());
    for start in records::claiming(&state) {
        if decide::stops_start(&start, &demos, reach) {
            let error = Failure::Stopped.message(&start.name, "");
            records::fail(tx, &start.launch, Step::Placing, error, now)?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Begun {
    Recorded,
    RecordedBefore,
    NameTaken,
}

fn placed(
    (caller, inherited): (&Caller, &shoal_core::env::Environment),
    chosen: &Chosen,
    asked: &Asked,
    environment: BTreeMap<String, String>,
) -> Placed {
    Placed {
        demo: Unplaced {
            id: asked.launch.clone(),
            name: chosen.name.clone(),
            preset: chosen.demo.preset,
            open: chosen.demo.open.clone(),
            scheme: chosen.demo.scheme,
            viewer_command: chosen.demo.viewer_command(),
            environment,
        },
        command: chosen.command.clone(),
        env: terminal_env(asked.env.clone(), inherited),
        tells: caller.has_space_above().then(|| caller.space_id.clone()),
    }
}

/// A caller outside any place names no place, so the worker never takes the
/// daemon's own place for the caller's.
fn terminal_env(
    env: Option<BTreeMap<String, String>>,
    inherited: &shoal_core::env::Environment,
) -> BTreeMap<String, String> {
    let mut terminal = crate::terminal::detached_start_environment(None, inherited);
    terminal.extend(env.unwrap_or_default());
    terminal
}

fn placement(start: &Start) -> Placement {
    Placement {
        workspace: start.workspace.clone(),
        demo: start.placed.demo.clone(),
        command: start.placed.command.clone(),
        env: start.placed.env.clone(),
    }
}

/// A PR's worktree config names the demo's command and its viewer, which the
/// daemon would run as the user.
fn ensure_starts_demos(space: &Space) -> Result<()> {
    if space.is_machine_work() {
        bail!(
            "space {} is the machine's own work, which starts no demos",
            space.label()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
