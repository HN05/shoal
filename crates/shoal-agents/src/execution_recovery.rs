use crate::execution::recovery::RecordExt as _;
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

#[derive(Clone, Copy)]
pub struct Restore<'a> {
    pub agents: &'a Agents,
    pub daemon: &'a dyn Daemon,
    pub execution_id: &'a ExecutionId,
    pub workspace_id: &'a SpaceId,
}

impl Restore<'_> {
    pub async fn prove(self, patience: Duration) -> Event {
        let proven = (self.agents)
            .pause_agent_execution(self.daemon, self.execution_id, self.workspace_id, patience)
            .await;
        Event::Proven(proven.map_err(failure))
    }

    pub async fn notify_waits(self, issue: &str) {
        (self.agents)
            .notify_restore_waits(self.daemon, self.execution_id, issue)
            .await;
    }

    pub async fn checkpoint(self) {
        self.daemon
            .checkpoints()
            .checkpoint_before_resume(self.workspace_id)
            .await;
    }

    pub async fn done_cancels(self, protection: &Protection) -> Event {
        let done = (self.agents)
            .done_cancels_restore(self.daemon, self.workspace_id, protection)
            .await;
        Event::DoneChecked(done.map_err(failure))
    }

    /// Takes the place as the agent stops, so restores and launches start in
    /// the order they arrived.
    pub async fn queue(self) -> Event {
        let queued = (self.agents)
            .queue_agent_restore(self.daemon, self.execution_id)
            .await;
        Event::Queued(queued.map_err(failure))
    }

    pub async fn admit(self) -> Event {
        let link = self.agents.agent_queue.link_restore(self.execution_id);
        let admitted = (self.agents)
            .admit_agent_restore(self.daemon, &link, self.workspace_id)
            .await;
        Event::Admitted(admitted.map_err(failure))
    }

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

    /// A new wrapper restores the record once this one finished.
    pub async fn hand_over(self, change: Option<PermissionChange>) -> Event {
        let handed = self
            .agents
            .hand_over_restart(self.daemon, self.execution_id, change);
        Event::HandedOver(handed.await.map_err(failure))
    }

    /// The restore's admission resumes the wrapper. The wake is not settled
    /// while the agent still stops.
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

pub fn failure(error: anyhow::Error) -> Failure {
    Failure {
        waits_out: waits_out(&error),
        error: format!("{error:#}"),
    }
}

/// A full disk or exhausted memory, such as a store that cannot write while
/// free disk space is low. The restore outlives them by trying again.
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

/// Without automatic recovery, `shoal resume` can restore the agent only once
/// what it left running outside its process group ended.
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

pub async fn release_restore(agents: &Agents, execution_id: &ExecutionId) {
    if let Err(error) = agents.release_tracked(execution_id).await {
        log!("claim of a restore that did not start not released: {error:#}");
    }
}

/// The waiting agent then finishes with its restore record instead of waiting
/// for load to recover.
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

#[derive(Clone, Copy)]
pub struct Resumes<'a> {
    pub restore: Restore<'a>,
    pub runs_under: Option<PermissionsConfig>,
    pub takes_narrowing: bool,
    pub skills: Option<&'a SkillDirectory>,
}

impl Resumes<'_> {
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

    pub async fn admitted(self, admitted: AdmittedRestore) -> Event {
        Event::Resumed(self.resume(Some(admitted)).await.map_err(failure))
    }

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

    /// Set only when it differs from the narrowing the agent ran with. An older
    /// wrapper, which does not take one, leaves the restore to a new wrapper.
    /// The record stays claimed until the agent starts.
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

type SavedNarrowing = (
    Option<PermissionsConfig>,
    Option<Box<recovery::LastSession>>,
);

#[cfg(test)]
mod tests;
