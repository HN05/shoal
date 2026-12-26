//! A restart that leaves its agent to a new wrapper. The old wrapper
//! finishes with the agent's record, which the agent queue restores at once,
//! in the slot the agent kept, and the restart follows the agent to the
//! execution the new wrapper registers, which answers it once the agent runs.
//! The restart's record names the agent until then.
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
use shoal_protocol::executions::TrackedAgent;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::Write;
use std::time::Duration;

impl Agents {
    /// Start the agent of `execution` in `space` in a new wrapper for
    /// the restart its wrapper `finished` with, through the agent queue,
    /// where the agent ran. A restart that cannot start it fails, leaving
    /// the record for `shoal resume`; one a stop cancelled starts nothing.
    /// One whose wrapper's end is unverified stays: that wrapper reattaches
    /// and reports its end again, or reconciliation forgets it, which ends
    /// the restart.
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

    /// Run the queue start worker for the admitted restore `start`, ending
    /// its entry when it cannot.
    async fn spawn_restore(&self, daemon: &dyn Daemon, start: &Start) -> Result<()> {
        let Err(error) = crate::queued_starts::spawn_start(&self.operations, &self.paths, start)
        else {
            return Ok(());
        };
        self.fail_queue_entry(daemon, &start.id, &format!("{error:#}"))
            .await?;
        Err(error)
    }

    /// Start the new wrapper of each restart whose agent's wrapper finished
    /// with no start recorded for it, as the daemon that handed the agent
    /// over exited first. Only a daemon that starts runs it: until then, the
    /// connection that hands an agent over starts its new wrapper itself.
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

    /// Track `agent`, which runs as `id` in `space` and restores its record
    /// when `recover`, as the agent of a new wrapper the queue entry `entry`
    /// started, and continue the restart whose start that entry is, if any.
    /// Both happen under the space's restart decision claim, so a request
    /// decides on the agent's restarts before the agent is tracked and its
    /// restart follows it, or after.
    pub async fn track_renewed_agent(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        (id, agent, recover): (&ExecutionId, &TrackedAgent, bool),
        entry: &QueueEntryId,
    ) {
        let deciding = self.claim_restart_decision(&space.id).await;
        if let Err(error) = &deciding {
            log!("restart decisions of {} not held: {error:#}", space.id);
        }
        let (space_id, name) = (&space.id, &space.name);
        (self.track_agent(daemon, id, agent, space_id, name, recover, Duration::ZERO)).await;
        self.continue_restart(daemon, entry, id).await;
    }

    /// The agent of `id`, which the queue entry `entry` started, continues
    /// the restart whose start that entry is, which its registration
    /// applied, as do the restarts recorded for the agent.
    pub async fn continue_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        entry: &QueueEntryId,
        id: &ExecutionId,
    ) {
        let (entry, to) = (entry.to_owned(), id.to_owned());
        let continued = (self.store)
            .write(move |tx| record::registered(tx, &entry, &to))
            .await;
        match continued {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!("restart not continued as execution {id}: {error:#}"),
        }
    }

    /// End the restart of the agent that ran as `execution` without
    /// starting it again, answering it with `reason`.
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

    /// End the restarts whose new wrapper's start left the agent queue
    /// before the agent registered, as a stop that cancels it or an expired
    /// start does. The restarts and the queue are read in one transaction.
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

    /// End the restarts in a new wrapper that `ends` picks, answering them
    /// with `reason`. A failure is logged, and leaves them recorded.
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

/// End the restart whose new wrapper the queue entry `entry` started,
/// which ended with `reason` before the agent registered.
pub(crate) fn fail_started_by(
    tx: &Write<'_>,
    entry: &QueueEntryId,
    reason: &str,
    failures: &Failures,
) -> Result<crate::follow_ups::FollowUps> {
    let started = |renewal: &Renewal| renewal.entry.as_ref() == Some(entry);
    end_renewals(tx, started, reason, failures)
}

/// Cancel the restarts that would start an agent of the space `id` in a
/// new wrapper, leaving its record for `shoal resume`. Requires the queue
/// gate, which a restart holds while it records its restore.
pub(crate) fn cancel_renewals(
    tx: &Write<'_>,
    id: &SpaceId,
    failures: &Failures,
) -> Result<crate::follow_ups::FollowUps> {
    let theirs = |renewal: &Renewal| renewal.space_id == *id;
    end_renewals(tx, theirs, record::CANCELLED, failures)
}

/// End the restarts in a new wrapper that `ends` picks, for `reason`.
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

/// Record that the queue entry `entry` starts the new wrapper of the
/// agent that ran as `execution`, in the transaction that queues it.
/// Refuses it with [`NotStarted`] when the restart was cancelled or another
/// entry starts it, so the queue holds no start for it.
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

/// A restart in a new wrapper that a stop cancelled, or that another
/// entry starts already.
#[derive(Debug)]
struct NotStarted;

impl std::fmt::Display for NotStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the restart was cancelled, or another start carries it on")
    }
}

impl std::error::Error for NotStarted {}

/// The restart in a new wrapper of the agent that ran as `execution`.
fn renewal_of(state: &shoal_store::State, execution: &ExecutionId) -> Result<Option<Renewal>> {
    let mut renewals = record::renewals(state)?.into_iter();
    Ok(renewals.find(|renewal| renewal.execution == *execution))
}

/// The IDs of every entry in the agent queue.
fn queued_ids(state: &shoal_store::State) -> HashSet<QueueEntryId> {
    (shoal_store::agent_queue::all(state).into_iter())
        .map(|entry| entry.id.clone())
        .collect()
}
