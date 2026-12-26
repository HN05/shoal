//! The operations of a stopped wrapper's wait for its restore, which
//! [`crate::executions::decide`] chooses step by step: proving the agent's
//! processes stopped, its place in the agent queue and its admission, a
//! restart's settlement and the agent's resume.
use crate::execution::recovery::RecordExt as _;
use crate::follow_ups::{Call, FollowUps};
use anyhow::{Context, Result};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use std::{io::ErrorKind, time::Duration};

use shoal_core::ai::SkillDirectory;

use crate::Agents;
use crate::config::permissions::{PermissionChange, PermissionsConfig};
use crate::control::Protection;
use crate::control::{AdmittedRestore, Pause};
use crate::daemon::Daemon;
use crate::execution::recovery;
use crate::executions::decide::{Event, Failure, Resumed, Settled};
use crate::log;

/// The stopped agent of `execution_id` in the space `workspace_id`, whose
/// wrapper waits for its restore.
#[derive(Clone, Copy)]
pub struct Restore<'a> {
    pub agents: &'a Agents,
    pub daemon: &'a dyn Daemon,
    pub execution_id: &'a ExecutionId,
    pub workspace_id: &'a SpaceId,
}

impl Restore<'_> {
    /// Check that the agent's processes stopped, probing for `patience`.
    pub async fn prove(self, patience: Duration) -> Event {
        let proven = (self.agents)
            .pause_agent_execution(self.daemon, self.execution_id, self.workspace_id, patience)
            .await;
        Event::Proven(proven.map_err(failure))
    }

    /// Tell the user, and a restart's requests, what `issue` holds the
    /// restore back for.
    pub async fn notify_waits(self, issue: &str) {
        (self.agents)
            .notify_restore_waits(self.daemon, self.execution_id, issue)
            .await;
    }

    /// Every process the agent left has stopped writing.
    pub async fn checkpoint(self) {
        self.agents
            .follow_up(
                self.daemon,
                FollowUps::call(Call::Checkpoint(self.workspace_id.clone())),
            )
            .await;
    }

    /// Whether `shoal done` leaves the restore after `protection` nothing to
    /// do.
    pub async fn done_cancels(self, protection: &Protection) -> Event {
        let done = (self.agents)
            .done_cancels_restore(self.daemon, self.workspace_id, protection)
            .await;
        Event::DoneChecked(done.map_err(failure))
    }

    /// Take a place in the agent queue as the agent stops, so restores and
    /// launches start in the order they arrived.
    pub async fn queue(self) -> Event {
        let queued = (self.agents)
            .queue_agent_restore(self.daemon, self.execution_id)
            .await;
        Event::Queued(queued.map_err(failure))
    }

    /// Wait until the agent queue hands the restore to this wrapper over its
    /// link.
    pub async fn admit(self) -> Event {
        let link = self.agents.agent_queue.link_restore(self.execution_id);
        let admitted = (self.agents)
            .admit_agent_restore(self.daemon, &link, self.workspace_id)
            .await;
        Event::Admitted(admitted.map_err(failure))
    }

    /// How the restart starts the agent again, once the space it restores
    /// in is verified.
    pub async fn settle(self) -> Event {
        let settled = async {
            (self.agents)
                .verify_restore_space(self.daemon, self.workspace_id)
                .await?;
            let (in_place, change) = self
                .agents
                .settle_restart(self.daemon, self.execution_id)
                .await?;
            anyhow::Ok(Settled { in_place, change })
        };
        Event::Settled(settled.await.map_err(failure))
    }

    /// Finish the wrapper of a restarted agent, keeping its record with
    /// `change` made to its permissions, which a new wrapper restores once
    /// this one finished.
    pub async fn hand_over(self, change: Option<PermissionChange>) -> Event {
        let handed = self
            .agents
            .hand_over_restart(self.daemon, self.execution_id, change);
        Event::HandedOver(handed.await.map_err(failure))
    }

    /// Start the waiting restore of the agent, which the user woke in its
    /// place; its admission then resumes the wrapper. Whether the wake is
    /// settled: `false` while the agent still stops, and a failure is
    /// logged.
    pub async fn wake(self) -> Event {
        let woken = (self.agents)
            .wake_waiting_restore(self.daemon, self.execution_id)
            .await;
        let settled = woken.unwrap_or_else(|error| {
            log!("agent restore not woken: {error:#}");
            true
        });
        Event::Woken { settled }
    }
}

/// An effect's failure, as a decision reads it.
pub fn failure(error: anyhow::Error) -> Failure {
    Failure {
        waits_out: waits_out(&error),
        error: format!("{error:#}"),
    }
}

/// Whether `error` comes from what a protection stop's restore waits out,
/// a full disk or exhausted memory, such as a store that cannot write while
/// free disk space is low, which the restore outlives by trying again.
fn waits_out(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        if let Some(rusqlite::Error::SqliteFailure(failure, _)) = cause.downcast_ref() {
            return matches!(
                failure.code,
                rusqlite::ErrorCode::DiskFull | rusqlite::ErrorCode::OutOfMemory
            );
        }
        cause.downcast_ref::<std::io::Error>().is_some_and(|error| {
            matches!(
                error.kind(),
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::OutOfMemory
            )
        })
    })
}

/// A protection stop without automatic recovery still ends what the agent
/// left running outside its process group, so `shoal resume` can restore
/// it.
pub async fn stop_survivors(restore: Restore<'_>) {
    match (restore.agents)
        .pause_agent_execution(
            restore.daemon,
            restore.execution_id,
            restore.workspace_id,
            crate::protocol::timing::PROCESS_PROOF_TIMEOUT,
        )
        .await
    {
        Ok(Pause::Paused) => {}
        Ok(Pause::Unproven(issue)) => {
            log!("the stopped agent's processes are not proven stopped: {issue}")
        }
        Err(error) => log!("stopped agent's processes not checked: {error:#}"),
    }
}

/// Release the claim a resume of the agent of `execution_id` in its wrapper
/// took on its record, once that restore did not start.
pub async fn release_restore(agents: &Agents, execution_id: &ExecutionId) {
    if let Err(error) = agents.release_tracked(execution_id).await {
        log!("claim of a restore that did not start not released: {error:#}");
    }
}

/// Resolves once a reload disables overload recovery, so a waiting agent
/// finishes with its restore record instead of waiting for load to recover.
pub async fn recovery_disabled(agents: &Agents) {
    let mut config = agents.config.watch();
    if config
        .wait_for(|config| !config.machine.overload.recovery.enabled)
        .await
        .is_err()
    {
        std::future::pending::<()>().await;
    }
}

/// What resumes the stopped agent of `restore`, which its wrapper runs
/// under `runs_under`, restoring it under another narrowing when
/// `takes_narrowing`.
#[derive(Clone, Copy)]
pub struct Resumes<'a> {
    pub restore: Restore<'a>,
    pub runs_under: Option<PermissionsConfig>,
    pub takes_narrowing: bool,
    /// The skill directory the agent's tool reads where the wrapper starts
    /// it again, when this daemon gave its plan.
    pub skills: Option<&'a SkillDirectory>,
}

impl Resumes<'_> {
    /// Give the restarted agent the restart's `change` to its permissions,
    /// and resume it in place.
    pub async fn restarted(self, change: Option<PermissionChange>) -> Event {
        let (agents, execution_id) = (self.restore.agents, self.restore.execution_id);
        let resumed = async {
            agents
                .give_restart_change(self.restore.daemon, execution_id, change)
                .await?;
            self.resume(None).await
        };
        Event::Resumed(resumed.await.map_err(failure))
    }

    /// Resume the agent whose restore the agent queue `admitted`.
    pub async fn admitted(self, admitted: AdmittedRestore) -> Event {
        Event::Resumed(self.resume(Some(admitted)).await.map_err(failure))
    }

    /// Resume the stopped agent with the workspace's ports, under the
    /// narrowing its saved record gives it, unless a stop cancelled its
    /// restore. `admitted` names an automatic restore.
    async fn resume(self, admitted: Option<AdmittedRestore>) -> Result<Option<Resumed>> {
        let Restore {
            agents,
            daemon,
            execution_id,
            workspace_id,
        } = self.restore;
        let ports = (agents.records.leases()).workspace_ports(&agents.store.state(), workspace_id);
        let (narrowing, saved) = self.saved_narrowing().await?;
        let resumed = (agents.resume_agent_execution(daemon, execution_id, admitted)).await;
        if saved.is_some() && !matches!(resumed, Ok(true)) {
            release_restore(agents, execution_id).await;
        }
        if !resumed? {
            return Ok(None);
        }
        let skills = self.skills;
        agents.install_python().await;
        (agents.install_resumed_skills(daemon, execution_id, workspace_id, skills)).await;
        if let Some(narrowing) = narrowing {
            agents
                .give_agent_narrowing(daemon, execution_id, narrowing)
                .await;
        }
        Ok(Some(Resumed {
            ports,
            narrowing,
            saved,
        }))
    }

    /// The narrowing the agent's saved record gives it when that differs
    /// from the one it ran with, which only a wrapper that `takes_narrowing`
    /// restores it under, as an older one leaves it to a new wrapper, and
    /// the record as its restore reads it, which this claims until the
    /// agent starts. An agent that saved nothing restores from its launch.
    async fn saved_narrowing(self) -> Result<SavedNarrowing> {
        let Restore {
            agents,
            execution_id,
            workspace_id,
            ..
        } = self.restore;
        let (run, execution) = (agents.claims.run().clone(), execution_id.clone());
        agents.release_abandoned_claims().await;
        let claimed = (agents.store)
            .write(move |tx| {
                if crate::saved_agents::rows::of_execution(&tx.state(), &execution).is_none() {
                    return Ok(None);
                }
                crate::saved_agents::rows::claim(tx, &run, &execution).map(Some)
            })
            .await
            .context("claim the agent's saved record")?;
        let Some(entry) = claimed else {
            return Ok((None, None));
        };
        let recovery::SavedValue::Stopped(record) = entry.value else {
            return Ok((None, None));
        };
        let narrowing = (self.runs_under)
            .filter(|ran| *ran != record.narrowing)
            .map(|_| record.narrowing);
        if narrowing.is_some() && !self.takes_narrowing {
            release_restore(agents, execution_id).await;
            let space = agents.shown_space(workspace_id);
            anyhow::bail!(
                "the agent's wrapper runs an earlier Shoal, which cannot restore it under the permissions it was given since; shoal resume {space} restores it in a new one"
            );
        }
        let saved = record.into_last_session(entry.execution, Some(entry.saved_at));
        Ok((narrowing, Some(Box::new(saved))))
    }
}

/// What [`Resumes::saved_narrowing`] returns.
type SavedNarrowing = (
    Option<PermissionsConfig>,
    Option<Box<recovery::LastSession>>,
);

#[cfg(test)]
mod tests;
