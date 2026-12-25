//! The old wrapper finishes with the agent's record, which the agent queue
//! restores at once, in the slot the agent kept. The restart follows the agent
//! to the execution the new wrapper registers, which answers it once the agent
//! runs. The restart's record names the agent until then.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use std::collections::HashSet;

use anyhow::Result;

use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use crate::model::Space;
use crate::queue::Start;
use crate::restarts::decide::Event;
use crate::restarts::failures::Failures;
use crate::restarts::record::{self, Renewal};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::Write;

impl Agents {
    /// A restart that cannot start the agent fails, leaving the record for
    /// `shoal resume`. One whose wrapper's end is unverified stays: that
    /// wrapper reattaches and reports its end again, or reconciliation forgets
    /// it, which ends the restart.
    pub async fn restart_in_new_wrapper(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        execution: &ExecutionId,
        finished: bool,
    ) {
        if !finished {
            return;
        }
        let entry = QueueEntryId::generate();
        // The queue gate keeps dispatch from reading the entry as lost
        // between its publication here and its insertion.
        let gate = match self.claim_admission().await {
            Ok(gate) => gate,
            Err(error) => {
                return self
                    .fail_renewal(daemon, execution, format!("{error:#}"))
                    .await;
            }
        };
        let renewed = execution.to_owned();
        let starts = move |tx: &Write<'_>, entry: &QueueEntryId| record_start(tx, &renewed, entry);
        let admitted = (self.admit_stopped_restore(daemon, space, execution, entry, starts)).await;
        drop(gate);
        let started = match admitted {
            Ok(start) => self.spawn_restore(daemon, &start).await,
            Err(error) if error.downcast_ref::<NotStarted>().is_some() => return,
            Err(error) => Err(error),
        };
        if let Err(error) = started {
            self.fail_renewal(daemon, execution, format!("{error:#}"))
                .await;
        }
    }

    async fn spawn_restore(&self, daemon: &dyn Daemon, start: &Start) -> Result<()> {
        let Err(error) = crate::queued_starts::spawn_start(&self.operations, &self.paths, start)
        else {
            return Ok(());
        };
        self.fail_queue_entry(daemon, &start.id, &format!("{error:#}"))
            .await?;
        Err(error)
    }

    /// The daemon that handed an agent over may have exited before it recorded
    /// the new wrapper's start. Only a daemon that starts runs this: until
    /// then, the connection that hands an agent over starts its new wrapper
    /// itself.
    pub async fn continue_interrupted_renewals(&self, daemon: &dyn Daemon) {
        if let Err(error) = self.continue_renewals(daemon).await {
            log!("restarts in a new wrapper not continued: {error:#}");
        }
    }

    async fn continue_renewals(&self, daemon: &dyn Daemon) -> Result<()> {
        let state = self.store.state();
        let unstarted: Vec<_> = (record::renewals(&state)?.into_iter())
            .filter(|renewal| renewal.entry.is_none())
            .filter(|renewal| shoal_store::executions::get(&state, &renewal.execution).is_none())
            .collect();
        for renewal in unstarted {
            let space = SpaceSelector::id(&renewal.space_id);
            match daemon.spaces().space(&space).await {
                Ok(space) => {
                    (self.restart_in_new_wrapper(daemon, &space, &renewal.execution, true)).await;
                }
                Err(error) => {
                    self.fail_renewal(daemon, &renewal.execution, format!("{error:#}"))
                        .await
                }
            }
        }
        Ok(())
    }

    pub async fn fail_renewal(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        execution: &ExecutionId,
        reason: String,
    ) {
        let execution = execution.to_owned();
        (self.end_renewals(
            daemon,
            move |renewal| renewal.execution == execution,
            reason,
        ))
        .await;
    }

    /// Reads the restarts and the queue in one transaction.
    pub async fn fail_lost_renewals(&self, daemon: &dyn crate::daemon::Daemon) -> Result<()> {
        let failures = self.restarts.failures.clone();
        let follow_ups = (self.store)
            .write(move |tx| {
                let queued = queued_ids(&tx.state());
                let lost = |renewal: &Renewal| {
                    (renewal.entry.as_ref()).is_some_and(|entry| !queued.contains(entry))
                };
                let reason = "its start from the agent queue ended before the agent ran";
                end_renewals(tx, lost, reason, &failures)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    async fn end_renewals(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        ends: impl Fn(&Renewal) -> bool + Send + 'static,
        reason: String,
    ) {
        let failures = self.restarts.failures.clone();
        let ended = (self.store)
            .write(move |tx| end_renewals(tx, ends, &reason, &failures))
            .await;
        match ended {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!("restarts in a new wrapper not ended: {error:#}"),
        }
    }
}

pub(crate) fn fail_started_by(
    tx: &Write<'_>,
    entry: &QueueEntryId,
    reason: &str,
    failures: &Failures,
) -> Result<crate::follow_ups::FollowUps> {
    let started = |renewal: &Renewal| renewal.entry.as_ref() == Some(entry);
    end_renewals(tx, started, reason, failures)
}

/// Requires the queue gate, which a restart holds while it records its restore.
/// Leaves the agent's record for `shoal resume`.
pub(crate) fn cancel_renewals(
    tx: &Write<'_>,
    id: &SpaceId,
    failures: &Failures,
) -> Result<crate::follow_ups::FollowUps> {
    let theirs = |renewal: &Renewal| renewal.space_id == *id;
    end_renewals(tx, theirs, record::CANCELLED, failures)
}

fn end_renewals(
    tx: &Write<'_>,
    ends: impl Fn(&Renewal) -> bool,
    reason: &str,
    failures: &Failures,
) -> Result<crate::follow_ups::FollowUps> {
    let mut renewals = record::renewals(&tx.state())?
        .into_iter()
        .filter(|renewal| ends(renewal));
    renewals.try_fold(Default::default(), |follow_ups, renewal| {
        let failed = record::fail_execution(tx, &renewal.execution, reason, failures)?;
        Ok(crate::follow_ups::FollowUps::and(follow_ups, failed))
    })
}

/// Runs in the transaction that queues the entry, so a refusal leaves the queue
/// no start for it.
fn record_start(
    tx: &Write<'_>,
    execution: &ExecutionId,
    entry: &QueueEntryId,
) -> Result<crate::follow_ups::FollowUps> {
    let follow_ups = record::step(tx, execution, &Event::Starts(entry))?;
    let renewal = renewal_of(&tx.state(), execution)?;
    if !renewal.is_some_and(|renewal| renewal.entry.as_ref() == Some(entry)) {
        return Err(NotStarted.into());
    }
    Ok(follow_ups)
}

#[derive(Debug)]
struct NotStarted;

impl std::fmt::Display for NotStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the restart was cancelled, or another start carries it on")
    }
}

impl std::error::Error for NotStarted {}

fn renewal_of(state: &shoal_store::State, execution: &ExecutionId) -> Result<Option<Renewal>> {
    let mut renewals = record::renewals(state)?.into_iter();
    Ok(renewals.find(|renewal| renewal.execution == *execution))
}

fn queued_ids(state: &shoal_store::State) -> HashSet<QueueEntryId> {
    (shoal_store::agent_queue::all(state).into_iter())
        .map(|entry| entry.id.clone())
        .collect()
}
