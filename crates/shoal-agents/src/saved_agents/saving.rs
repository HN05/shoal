//! Saving what a wrapper reports it stopped: its paused agent, with what
//! brings it back, and a command a pause stopped.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::report_ids::ReportId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::{Restorer, TrackedAgent};
use shoal_protocol::time::UnixTime;
use shoal_store::applied_reports::apply_once;
use std::collections::BTreeMap;

use anyhow::{Context as _, Result};

use super::pauses::{self, Halt, Paused};
use super::rows::{self, Restore};
use crate::Agents;
use crate::execution::recovery::{Record, RecordExt as _, Stage};
use crate::follow_ups::FollowUps;
use crate::log;

/// The agent a wrapper paused, as it reported the pause.
pub struct PausedAgent<'a> {
    pub space: &'a SpaceId,
    pub execution: &'a ExecutionId,
    pub agent: &'a TrackedAgent,
    pub halt: &'a Halt,
    /// Its restore command restores it without the user.
    pub restores: bool,
    /// The variables of its terminal host, which a restore the agent queue
    /// starts runs with.
    pub environment: BTreeMap<String, String>,
}

impl Agents {
    /// Save the agent `paused` names, deciding what restores it besides
    /// `shoal resume`, which this returns. An agent that cannot be saved
    /// fails its execution's connection, so the execution stays recorded
    /// for reconciliation to save once its processes are proven stopped.
    pub async fn save_paused_agent(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        paused: PausedAgent<'_>,
    ) -> Result<Restorer> {
        let (space, execution) = (paused.space.clone(), paused.execution.clone());
        let (agent, halt) = (paused.agent.clone(), paused.halt.clone());
        let (restores, environment) = (paused.restores, paused.environment);
        let saved = self.write_saved(daemon, move |tx| {
            let recorded = shoal_store::find_execution(&tx.state(), &execution)?;
            let (place, wrapper) = match recorded {
                Some(recorded) => (recorded.origin, recorded.wrapper),
                None => (None, None),
            };
            let wrapper_known = wrapper.is_some();
            let decided = pauses::decide(
                &halt,
                Paused {
                    restores,
                    wrapper_known,
                },
            );
            let restore = match (decided.restorer, wrapper) {
                (Restorer::Wrapper, Some(wrapper)) => Restore::Wrapper(wrapper),
                (Restorer::Queue, _) => Restore::Queue(environment),
                _ => Restore::User,
            };
            let record = Record::new(&agent, decided.cause.as_ref(), Stage::Stopped, place);
            let key = (&space, &execution);
            let follow_ups = rows::save_agent(tx, key, record, Some(restore), UnixTime::now())?;
            Ok((decided.restorer, follow_ups))
        });
        saved
            .await
            .with_context(|| format!("save paused agent {}", paused.execution))
    }

    /// Leave the restore of the agent stopped as `execution`, whose waiting
    /// wrapper's session ended, to the agent queue, which starts it with
    /// `environment`. An agent that saved nothing has nothing to restore.
    pub async fn leave_restore_to_queue(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        execution: &ExecutionId,
        environment: &BTreeMap<String, String>,
    ) -> Restorer {
        let (execution, environment) = (execution.clone(), environment.clone());
        let left = self.write_saved(daemon, move |tx| {
            rows::request_restore(tx, &execution, environment)
        });
        match left.await {
            Ok(true) => Restorer::Queue,
            Ok(false) => Restorer::User,
            Err(error) => {
                log!("a restore not left to the agent queue: {error:#}");
                Restorer::User
            }
        }
    }

    /// Keep the command `argv`, which a pause stopped as `execution`, for
    /// `shoal resume` to report.
    pub async fn save_stopped_command(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        execution: &ExecutionId,
        (argv, report): (Vec<String>, ReportId),
    ) -> Result<()> {
        let (space, execution) = (space.clone(), execution.clone());
        (self.write_saved(daemon, move |tx| {
            let saved = save_command(tx, (&space, &execution), (argv, report), UnixTime::now());
            Ok(((), saved?))
        }))
        .await
    }
}

/// Keep `argv`, a command the stop of the space's execution ended, for
/// `shoal resume`, as `report` reports it at `now`. A report sent again
/// after a lost answer keeps nothing more, even once a resume took the
/// command it kept.
pub(crate) fn save_command(
    tx: &shoal_store::Write<'_>,
    key: (&SpaceId, &ExecutionId),
    (argv, report): (Vec<String>, ReportId),
    now: UnixTime,
) -> Result<FollowUps> {
    let saved = apply_once(tx, &report, |tx| rows::save_command(tx, key, argv, now))?;
    Ok(saved.unwrap_or_default())
}

#[cfg(test)]
mod tests;
