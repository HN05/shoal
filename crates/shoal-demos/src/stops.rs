//! The stops of a workspace's demos that its completion records in its own
//! transaction. Each stop names one demo's execution and runs after the
//! commit, or after a restart, until it ends. A demo that ends first takes
//! its stop with it, so a later demo of the same name is never stopped.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::records::DemoKind;
use crate::starts::{self, Reach};
use crate::{Demos, daemon::Daemon, log, time::UnixTime};

shoal_store::stored_record! {
    pub(crate) DueStopKind(DueStop) kind demo_stops {
        const REFERENCES: &'static [Reference<DueStop>] = &[Reference::kind::<DemoKind>(
            "demo",
            |stop| Some(Key::new(stop.execution_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(stop: &DueStop) -> Key {
            Key::new(stop.execution_id.as_str())
        }

        fn space(stop: &DueStop) -> Option<SpaceId> {
            Some(stop.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = DueStopWriter;
    samples = tests::due_stops();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct DueStop {
    execution_id: ExecutionId,
    workspace_id: SpaceId,
}

/// The stops that [`plan`] recorded, for [`Demos::run_stops`].
#[derive(Debug, PartialEq, Eq)]
pub struct Planned(Vec<DueStop>);

/// Record a stop of each demo that `workspace` runs, and fail its starts
/// that run no demo yet, as `shoal demo stop` fails them.
pub fn plan(tx: &Write<'_>, workspace: &SpaceId) -> Result<Planned> {
    let reach = Reach {
        workspace: Some(workspace.clone()),
        name: None,
    };
    starts::fail_stopped(tx, &reach, UnixTime::now())?;
    let demos = crate::records::list(&tx.state(), Some(workspace));
    let due: Vec<DueStop> = (demos.into_iter())
        .map(|demo| DueStop {
            execution_id: demo.execution_id,
            workspace_id: demo.workspace_id,
        })
        .collect();
    for stop in &due {
        tx.put(&DueStopWriter::new(), stop.clone());
    }
    Ok(Planned(due))
}

impl Demos {
    /// Returns the first failure once every stop has run.
    pub async fn run_stops(&self, daemon: &dyn Daemon, planned: Planned) -> Result<()> {
        let mut failed = Ok(());
        for stop in planned.0 {
            failed = failed.and(self.run_stop(daemon, &stop).await);
        }
        failed
    }

    /// Run the stops that a restart interrupted.
    pub async fn resume_stops(&self, daemon: &dyn Daemon) {
        for stop in due(&self.store.state()) {
            if let Err(error) = self.run_stop(daemon, &stop).await {
                log!("demo {} did not stop: {error:#}", stop.execution_id);
            }
        }
    }

    /// The stop ends in its own write once it has run, whatever its outcome,
    /// so a restart repeats only a stop that had not ended.
    async fn run_stop(&self, daemon: &dyn Daemon, stop: &DueStop) -> Result<()> {
        if !is_due(&self.store.state(), stop) {
            return Ok(());
        }
        let execution = vec![stop.execution_id.clone()];
        let stopped = (self.stop_executions(daemon, execution, EndCause::DemoStop)).await;
        let ended = stop.clone();
        (self.store)
            .write(move |tx| {
                end(tx, &ended);
                Ok(())
            })
            .await?;
        stopped
    }
}

fn is_due(state: &State, stop: &DueStop) -> bool {
    (state.get::<DueStopKind>(&Key::new(stop.execution_id.as_str()))).is_some_and(|due| due == stop)
}

fn end(tx: &Write<'_>, stop: &DueStop) {
    if is_due(&tx.state(), stop) {
        tx.remove(&DueStopWriter::new(), &Key::new(stop.execution_id.as_str()));
    }
}

fn due(state: &State) -> Vec<DueStop> {
    state.all::<DueStopKind>().cloned().collect()
}

#[cfg(test)]
mod tests;
