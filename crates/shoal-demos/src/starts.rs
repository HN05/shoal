//! Starting a demo in place of the running demo of its name, as
//! `docs/design/demos.md` describes: a request chooses the demo, reserves
//! what its preset needs and records the start, which the driver then moves
//! on through its states until the demo runs or the start fails.
mod changes;
mod choice;
mod decide;
mod driver;
mod follow_ups;
mod provide;
mod records;

use shoal_protocol::agent_ends::EndCause;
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

use crate::{
    Demos,
    daemon::{Daemon, Placement},
    log,
    time::UnixTime,
};
use changes::Changes;
pub use changes::Client;
use choice::Chosen;
pub(crate) use decide::Reach;
use decide::{Effect, Failure, Replacement};
use provide::Provider;
pub(crate) use records::Step;
use records::{Placed, Start, State};

impl Demos {
    /// Start the demo `asked` names in `selector`'s workspace, as `caller`
    /// starts it, in place of the running demo of its name, and answer once
    /// it runs; busy or waiting for an approval when what its preset needs
    /// is. A request sent again finds the start it began, by its launch.
    /// Once `client` says its client hung up, the request ends at its next
    /// wait; a step that changes something finishes first, so the caller
    /// runs it apart from the request.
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
                if self.begin(daemon, &space.id, placed).await? != Begun::Raced {
                    break;
                }
            }
        }
        let demo = self
            .outcome(daemon, &space.id, &asked.launch, client)
            .await?;
        Ok(Allocation::Granted(demo))
    }

    /// Record that the worker placing the demo start `launch` failed with
    /// `error`, which that start answers.
    pub async fn fail_start(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        launch: String,
        error: String,
    ) -> Result<()> {
        let workspace = daemon.spaces().space(selector).await?.id;
        let Some(start) = self.find(&launch).await? else {
            return Ok(());
        };
        if start.workspace != workspace {
            return Ok(());
        }
        let error = format!("demo {} did not start: {error}", start.name);
        self.fail(&launch, Step::Placing, error).await
    }

    /// Record `place`, which the worker placing the demo start `launch`
    /// opened, whose screen the start reads should its demo not run.
    pub async fn record_place(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        launch: String,
        place: Origin,
    ) -> Result<()> {
        let workspace = daemon.spaces().space(selector).await?.id;
        (self.store)
            .write(move |tx| match records::find(tx, &launch)? {
                Some(start) if start.workspace == workspace => {
                    records::placed_in(tx, &launch, place)
                }
                Some(_) | None => Ok(()),
            })
            .await
    }

    /// Note that `execution` ends, before its record goes: when its demo's
    /// command never ran, its start fails with what its place showed.
    pub async fn execution_ending(&self, daemon: &dyn Daemon, execution: &ExecutionId) {
        if let Err(error) = self.fail_unrun(daemon, execution).await {
            log!("demo of execution {execution}: {error:#}");
        }
    }

    /// Fail the start of the demo `execution` runs, while its command has
    /// not run.
    async fn fail_unrun(&self, daemon: &dyn Daemon, execution: &ExecutionId) -> Result<()> {
        let Some(launch) = self.unrun_launch(execution).await? else {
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

    /// Fail the start of the demo `execution` runs, while its command has
    /// not run, with `error`.
    pub async fn fail_start_of(&self, execution: &ExecutionId, error: String) -> Result<()> {
        let Some(launch) = self.unrun_launch(execution).await? else {
            return Ok(());
        };
        let error = format!("demo {} did not start: {error}", launch.name);
        self.fail(&launch.id, Step::Placing, error).await
    }

    /// The launch of the demo `execution` runs, while its command has not
    /// run.
    async fn unrun_launch(&self, execution: &ExecutionId) -> Result<Option<Launch>> {
        let id = execution.to_owned();
        (self.store)
            .read(move |db| crate::records::unrun_launch(db, &id))
            .await
    }

    /// Stop the running demo of `name` other than `launch`'s, and wait until
    /// it ends: the demo releases what it leased, such as the workspace's
    /// simulator, only as it ends. Safe to repeat, since nothing of the
    /// start is recorded yet.
    async fn replace_running(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
        name: &str,
        launch: &str,
        client: &Client,
    ) -> Result<()> {
        let mut changes = Changes::of(self, client.clone());
        let mut asked: Option<(ExecutionId, UnixTime)> = None;
        loop {
            changes.mark_seen();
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

    /// Whether the launch `launch` began a start, recorded or running.
    async fn started(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
        launch: &str,
    ) -> Result<bool> {
        if self.find(launch).await?.is_some() {
            return Ok(true);
        }
        Ok(self.running(daemon, workspace, launch).await?.is_some())
    }

    /// Record the start of what `placed` places, in place of an earlier
    /// start of its name, and start its first effect, holding the operation
    /// guard from before the record until the effect starts; a start of its
    /// launch recorded before stays as it is.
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
                if records::find(tx, &launch)?.is_some() {
                    return Ok(Err(Begun::Before));
                }
                let name = placed.demo.name.clone();
                let running = (crate::records::list(tx, Some(&workspace))?.iter())
                    .any(|demo| demo.launch.name == name);
                let Some((state, effect)) = decide::begin(running) else {
                    return Ok(Err(Begun::Raced));
                };
                let now = UnixTime::now();
                if let Some(earlier) = records::claim(tx, &workspace, &name)? {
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

    /// Wait until the start of `launch` runs its demo, which it answers
    /// with, or fails.
    async fn outcome(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
        launch: &str,
        client: Client,
    ) -> Result<Box<Running>> {
        let mut changes = Changes::of(self, client);
        loop {
            changes.mark_seen();
            let state = self.find(launch).await?.map(|start| start.state);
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

    /// Start `effect` of `start`, which a transition just recorded, under
    /// the operation guard the caller holds since before it recorded the
    /// transition. A failure to place the demo fails the start; others are
    /// logged.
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

    /// Tell the space above the start's caller that its demo runs and how
    /// to open it.
    async fn announce(&self, daemon: &dyn Daemon, start: &Start) -> Result<()> {
        let Some(tells) = &start.placed.tells else {
            return Ok(());
        };
        let Some(space) = daemon.spaces().find_space(&start.workspace).await? else {
            return Ok(());
        };
        let name = &start.name;
        let message = format!(
            "Demo {name} is running; open it with shoal demo {name} --workspace {}",
            space.number
        );
        daemon
            .alerts()
            .send_up(&Caller::of_space(tells.clone()), message)
            .await
    }

    /// Fail the starts a stop that reaches `reach` fails, before it asks the
    /// recorded demos to stop: a wrapper whose start ended is refused, and
    /// one recorded before is among those demos.
    pub(crate) async fn fail_stopped_starts(&self, reach: Reach) -> Result<()> {
        (self.store)
            .write(move |tx| {
                let demos = crate::records::list(tx, reach.workspace.as_ref())?;
                let now = UnixTime::now();
                for start in records::claiming(tx)? {
                    if decide::stops_start(&start, &demos, &reach) {
                        let error = Failure::Stopped.message(&start.name, "");
                        records::fail(tx, &start.launch, Step::Placing, error, now)?;
                    }
                }
                Ok(())
            })
            .await
    }

    /// Fail the start of `launch`, while it is in `from`, with `error`.
    async fn fail(&self, launch: &str, from: Step, error: String) -> Result<()> {
        let launch = launch.to_owned();
        (self.store)
            .write(move |tx| records::fail(tx, &launch, from, error, UnixTime::now()))
            .await
    }

    async fn find(&self, launch: &str) -> Result<Option<Start>> {
        let launch = launch.to_owned();
        self.store.read(move |db| records::find(db, &launch)).await
    }

    /// The running demo of `launch` in `workspace`.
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

/// How a request's attempt to record its start went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Begun {
    /// It recorded the start and started its first effect.
    Recorded,
    /// A request for its launch recorded the start before.
    Before,
    /// A demo took its name since it replaced the earlier one.
    Raced,
}

/// What the start of `chosen`, which `asked` asks for, places, its preset
/// giving its command `environment`. A start from no terminal opens where a
/// queued agent from no terminal does, from the daemon that inherited
/// `inherited`, and only a caller whose space above hears of what it starts
/// names that space.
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

/// The variables of the terminal whose host opens a start's place: `env`,
/// the caller's, over those of a start from no terminal of the daemon that
/// inherited `inherited`. A caller outside any place thus names none, so
/// the worker never takes the daemon's own place for the caller's.
fn terminal_env(
    env: Option<BTreeMap<String, String>>,
    inherited: &shoal_core::env::Environment,
) -> BTreeMap<String, String> {
    let mut terminal = crate::terminal::detached_start_environment(None, inherited);
    terminal.extend(env.unwrap_or_default());
    terminal
}

/// The placement of `start`'s demo.
fn placement(start: &Start) -> Placement {
    Placement {
        workspace: start.workspace.clone(),
        demo: start.placed.demo.clone(),
        command: start.placed.command.clone(),
        env: start.placed.env.clone(),
    }
}

/// Refuses a demo in `space` when it is the machine's own work: a PR's
/// worktree config names the demo's command and its viewer, which the daemon
/// would run as the user.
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
