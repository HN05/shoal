//! A firing's way to a run, the same whatever its source.
use std::sync::Arc;

use anyhow::{Context as _, Result};
use shoal_core::triggers::{Overlap, filter, input::Input};
use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::launches::Launch;
use shoal_protocol::triggers::{Fired, RunOrigin, RunOutcome, TriggerRun};

use super::{
    Configured,
    state::{self, Started, Waiting},
};
use crate::{Runner, daemon::Daemon, time::UnixTime};

pub(super) struct Firing {
    pub origin: RunOrigin,
    /// The source's input, which the filter, templates and key read.
    pub input: Input,
    pub at: UnixTime,
    /// The issue or PR a polling source fires for.
    pub item: Option<ItemRef>,
    /// Whether the firing takes the request of `item`, whose label the
    /// trigger consumes, before it launches.
    pub consumes: bool,
}

impl Firing {
    /// The firing of the run `run` recorded, without its input, which its
    /// recovery no longer reads.
    pub fn recorded(run: &TriggerRun) -> Self {
        Self {
            origin: run.origin,
            input: Input::default(),
            at: run.at,
            item: run.item.clone(),
            consumes: false,
        }
    }
}

/// A run, with what it waits to launch while queued.
pub(super) struct Ran {
    pub run: TriggerRun,
    pub waiting: Option<Waiting>,
}

impl From<TriggerRun> for Ran {
    fn from(run: TriggerRun) -> Self {
        Self { run, waiting: None }
    }
}

/// What a firing's launch meets: a run of the trigger that waits to
/// launch, or else the trigger's last launch, while its agent runs or
/// waits in the agent queue.
enum Overlapping {
    Free,
    Waiting,
    Busy(Started),
}

impl Runner {
    /// Fire `trigger` with `firing`, once the runs a restart left launching
    /// settled: the run it recorded, or the filter condition that dropped
    /// it.
    pub(super) async fn fire_trigger(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        firing: Firing,
    ) -> Result<Fired> {
        if let Some(condition) = filter::failing(&trigger.trigger.filter, &firing.input.document) {
            let condition = condition.to_string();
            let item = firing.item.clone();
            return Ok(Fired::Dropped { condition, item });
        }
        self.recover_launches(daemon, trigger, firing.at).await?;
        let run = match self.prepared_launch(trigger, &firing).await? {
            Ok(waiting) => {
                self.launch_firing(daemon, trigger, &firing, waiting)
                    .await?
            }
            Err(run) => {
                self.record_firing(trigger, &firing, &run).await?;
                run
            }
        };
        Ok(Fired::Ran { run })
    }

    /// The launch `firing` asks of `trigger`, and its key, or the run that
    /// ends it first: failed for a lookup or value its launch cannot take,
    /// a duplicate for a key a recent run had.
    async fn prepared_launch(
        &self,
        trigger: &Configured,
        firing: &Firing,
    ) -> Result<Result<Waiting, TriggerRun>> {
        let key = match firing_key(trigger, &firing.input) {
            Ok(key) => key,
            Err(error) => return Ok(Err(failed(firing, &error))),
        };
        if let Some(key) = &key
            && self.key_is_live(trigger, key, firing.at).await?
        {
            let reason = format!("a run within key_window had key {key}");
            return Ok(Err(run(firing, RunOutcome::Duplicate, Some(reason))));
        }
        let repository = trigger.repository.as_ref().map(ToString::to_string);
        Ok(
            match trigger.trigger.launch.launch(&firing.input, repository) {
                Ok(launch) => Ok(Waiting { launch, key }),
                Err(error) => Err(failed(firing, &error)),
            },
        )
    }

    /// Send the task of `waiting` to the agent of the live space the
    /// continuing trigger started for its subject, else launch it, for the
    /// run `id` of `firing`: how the run ended, unless an error kept it
    /// from ending.
    pub(super) async fn dispatch(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        (id, firing): (i64, &Firing),
        waiting: Waiting,
    ) -> Result<Ran> {
        let continued = (self.continued_space(&**daemon, trigger, &waiting.launch)).await?;
        match continued {
            Some(continued) => {
                let run = self.continue_space(&**daemon, trigger, firing, waiting, continued);
                Ok(run.await.into())
            }
            None => {
                self.run_launch(daemon, trigger, (id, firing), waiting)
                    .await
            }
        }
    }

    /// Launch what `firing` asks for, unless the trigger's last space
    /// still has its agent and its overlap skips the firing or queues it.
    async fn run_launch(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        (id, firing): (i64, &Firing),
        waiting: Waiting,
    ) -> Result<Ran> {
        let overlapping = (self.overlapping(&**daemon, trigger, &waiting.launch)).await?;
        match (overlapping, trigger.trigger.overlap) {
            (Overlapping::Free, _) | (_, Overlap::Parallel) => {
                let run = self
                    .launch_trigger(daemon, trigger, (id, firing), waiting)
                    .await?;
                Ok(run.into())
            }
            (Overlapping::Waiting, _) => {
                let reason = "an earlier firing already waits for the last run's agent".to_owned();
                Ok(run(firing, RunOutcome::Skipped, Some(reason)).into())
            }
            (Overlapping::Busy(busy), Overlap::Skip) => {
                let reason = format!("the agent of {busy}, from the last run, has not stopped");
                Ok(run(firing, RunOutcome::Skipped, Some(reason)).into())
            }
            (Overlapping::Busy(busy), Overlap::Queue) => Ok(queued(firing, waiting, busy)),
        }
    }

    /// What `launch`, which would start a new space, meets: a queued run of
    /// the trigger, whatever its last agent does now, else the trigger's
    /// last launch while its agent runs or is queued; a launch in an
    /// existing workspace meets none.
    async fn overlapping(
        &self,
        daemon: &dyn Daemon,
        trigger: &Configured,
        launch: &Launch,
    ) -> Result<Overlapping> {
        if launch.in_workspace.is_some() {
            return Ok(Overlapping::Free);
        }
        let (scope, name) = (trigger.scope(), trigger.name.clone());
        let records = self.store.state();
        let queued = state::queued(&records, &scope, &name).is_some();
        let last = state::last_started(&records, &scope, &name);
        if queued {
            return Ok(Overlapping::Waiting);
        }
        let Some((run, started)) = last else {
            return Ok(Overlapping::Free);
        };
        let started = self.opened_space(daemon, run, started).await?;
        Ok(match self.still_running(daemon, &started).await? {
            true => Overlapping::Busy(started),
            false => Overlapping::Free,
        })
    }

    /// What the run `run` launched: the space its queue entry opened once
    /// it did, which the run then records, else what it recorded.
    async fn opened_space(
        &self,
        daemon: &dyn Daemon,
        run: i64,
        started: Started,
    ) -> Result<Started> {
        let Started::Entry(entry) = &started else {
            return Ok(started);
        };
        let Some(space) = daemon.queue().started_launch(entry).await? else {
            return Ok(started);
        };
        let opened = space.clone();
        self.store
            .write(move |tx| {
                state::opened(tx, run, &opened);
                Ok(())
            })
            .await?;
        Ok(Started::Space(space))
    }

    /// Whether the agent `started` names still runs or waits: a space's
    /// agent, or a launch that waits in the agent queue or runs in the
    /// space it opened.
    pub(super) async fn still_running(
        &self,
        daemon: &dyn Daemon,
        started: &Started,
    ) -> Result<bool> {
        let space = match started {
            Started::Space(space) => space.clone(),
            Started::Entry(entry) => {
                if daemon.queue().live_queue_entries().await?.contains(entry) {
                    return Ok(true);
                }
                match daemon.queue().started_launch(entry).await? {
                    Some(space) => space,
                    None => return Ok(false),
                }
            }
        };
        Ok(daemon.agents().agent_spaces().await?.contains(&space))
    }

    /// Whether a run of the trigger started within its key window had the
    /// key `input` gives; false when it gives none, or one that fails to
    /// render, which the firing then records.
    pub(super) async fn input_key_is_live(
        &self,
        trigger: &Configured,
        input: &Input,
        now: UnixTime,
    ) -> Result<bool> {
        match firing_key(trigger, input) {
            Ok(Some(key)) => self.key_is_live(trigger, &key, now).await,
            Ok(None) | Err(_) => Ok(false),
        }
    }

    /// Whether a run of the trigger started within its key window had
    /// `key`.
    async fn key_is_live(&self, trigger: &Configured, key: &str, now: UnixTime) -> Result<bool> {
        let (scope, name, key) = (trigger.scope(), trigger.name.clone(), key.to_owned());
        self.store
            .write(move |tx| Ok(state::key_is_live(tx, &scope, &name, &key, now)))
            .await
    }

    /// Record `firing` as a failed run of `trigger`, since `error` kept its
    /// source from reading the firing's input.
    pub(super) async fn fail_firing(
        &self,
        trigger: &Configured,
        firing: &Firing,
        error: anyhow::Error,
    ) -> Result<Fired> {
        let (scope, name, run) = (
            trigger.scope(),
            trigger.name.clone(),
            failed(firing, &error),
        );
        let recorded = run.clone();
        self.store
            .write(move |tx| {
                state::record(tx, &scope, &name, &recorded, None);
                Ok(())
            })
            .await?;
        Ok(Fired::Ran { run })
    }
}

/// The key of a firing of `trigger` with `input`: its `key` rendered, else
/// the source's default.
fn firing_key(trigger: &Configured, input: &Input) -> Result<Option<String>> {
    match &trigger.trigger.key {
        Some(key) => Ok(Some(key.render(input).context("key")?)),
        None => Ok(input.default_key.clone()),
    }
}

/// The queued run of `firing`, which launches what `waiting` names once
/// the agent `busy` names stops.
fn queued(firing: &Firing, waiting: Waiting, busy: Started) -> Ran {
    let (space_id, queue_entry) = busy.columns();
    let run = TriggerRun {
        space_id: space_id.cloned(),
        queue_entry: queue_entry.cloned(),
        ..run(firing, RunOutcome::Queued, None)
    };
    Ran {
        run,
        waiting: Some(waiting),
    }
}

/// The run of `firing` that `error` failed.
pub(super) fn failed(firing: &Firing, error: &anyhow::Error) -> TriggerRun {
    run(firing, RunOutcome::Failed, Some(format!("{error:#}")))
}

pub(super) fn run(firing: &Firing, outcome: RunOutcome, reason: Option<String>) -> TriggerRun {
    TriggerRun {
        at: firing.at,
        origin: firing.origin,
        outcome,
        reason,
        space_id: None,
        queue_entry: None,
        item: firing.item.clone(),
    }
}
