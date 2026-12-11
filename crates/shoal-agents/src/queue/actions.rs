//! What `shoal queue` does to a waiting entry: start it now or cancel it. Each
//! operation holds the queue gate, so dispatch cannot start the entry
//! meanwhile.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::{Context as _, Result, bail, ensure};
use rusqlite::{OptionalExtension, params};

use super::{
    Grant,
    blockers::Readiness,
    store::{ENTRY_COLUMNS, entry as queue_entry},
};
use crate::Agents;
use crate::daemon::Daemon;
use crate::daemon::Records;
use crate::executions::StopRequest;
use crate::model::QueueEntry;
use crate::state::QueueKind;
use crate::state::QueueState;
use shoal_daemon_base::callers::Caller;

impl Agents {
    /// The entry with the ID `selector` among those `caller` may act on, if
    /// one has it.
    async fn find_entry(
        &self,
        daemon: &dyn Daemon,
        selector: &str,
        caller: &Caller,
    ) -> Result<Option<QueueEntry>> {
        let entries = daemon.scope().reachable_queue(caller).await?;
        Ok(entries.into_iter().find(|entry| entry.id == selector))
    }

    pub async fn selected_entry(
        &self,
        daemon: &dyn Daemon,
        selector: &str,
        caller: &Caller,
    ) -> Result<QueueEntry> {
        self.find_entry(daemon, selector, caller)
            .await?
            .with_context(|| format!("{selector} is not in the agent queue"))
    }

    /// The waiting entry `selector` names; `starting` says what to do with
    /// one that already starts.
    pub async fn waiting_entry(
        &self,
        daemon: &dyn Daemon,
        selector: &str,
        caller: &Caller,
        starting: &str,
    ) -> Result<QueueEntry> {
        let entry = self.selected_entry(daemon, selector, caller).await?;
        waiting(entry, starting)
    }

    /// The execution of the stopped agent whose wrapper waits for `entry`,
    /// a restore the daemon does not start itself.
    pub async fn waiting_wrapper(&self, entry: &QueueEntry) -> Result<Option<ExecutionId>> {
        if entry.kind != QueueKind::Restore || self.restores_stopped_agent(&entry.id).await? {
            return Ok(None);
        }
        entry
            .execution
            .clone()
            .context("the queued restore names no stopped agent")
            .map(Some)
    }

    /// Start the waiting restore of `execution` now, regardless of the limits,
    /// as its waiting wrapper asks when the user wakes the agent in its place.
    /// Does nothing once it starts or leaves the queue. Returns `false` while
    /// the agent still stops, before its wrapper waits over its link.
    pub async fn wake_waiting_restore(
        &self,
        daemon: &dyn Daemon,
        execution: &ExecutionId,
    ) -> Result<bool> {
        let _gate = self.claim_admission().await?;
        if !self.agent_queue.restore_links().contains(execution) {
            return Ok(false);
        }
        let entries = daemon.scope().reachable_queue(Caller::root()).await?;
        let waiting = entries.into_iter().find(|entry| {
            entry.kind == QueueKind::Restore
                && entry.state == QueueState::Queued
                && entry.execution.as_ref() == Some(execution)
        });
        if let Some(entry) = waiting {
            self.start_waiting(daemon, entry, false).await?;
        }
        Ok(true)
    }

    /// Start the waiting entry `selector` names now, regardless of the
    /// limits, or for `here` mark the launch it names starting for the
    /// caller, which starts it in its own process. An entry already starting
    /// is returned as it is, unless `here`. A launch that something still
    /// blocks is refused.
    pub async fn queue_start(
        &self,
        daemon: &dyn Daemon,
        selector: &str,
        here: bool,
    ) -> Result<QueueEntry> {
        let _gate = self.claim_admission().await?;
        let entry = self
            .selected_entry(daemon, selector, Caller::root())
            .await?;
        // A start that admission, or another caller, made first is the start
        // this request asks for. Only a caller that runs the launch itself
        // needs it waiting.
        if !here && entry.state == QueueState::Starting {
            return Ok(entry);
        }
        let entry = waiting(entry, "")?;
        ensure!(
            !here || entry.kind == QueueKind::Launch,
            "{} is not a launch, so only the agent queue starts it",
            entry.name
        );
        self.start_waiting(daemon, entry, here).await
    }

    /// Start the waiting `entry` now, regardless of the limits, as
    /// [`Manager::queue_start`] does, leaving a launch to the caller when
    /// `here`. Requires the queue gate.
    pub async fn start_waiting(
        &self,
        daemon: &dyn Daemon,
        mut entry: QueueEntry,
        here: bool,
    ) -> Result<QueueEntry> {
        if matches!(entry.kind, QueueKind::Command | QueueKind::SeedBuild) {
            ensure!(
                self.agent_queue.admit_oneshot(&entry.id) == Some(true),
                "{} is no longer waiting",
                entry.name
            );
            entry.state = QueueState::Starting;
            return Ok(entry);
        }
        self.ensure_unblocked(daemon, &entry).await?;
        match self.waiting_wrapper(&entry).await? {
            Some(execution) => self.grant_now(&entry, &execution).await?,
            None => {
                let start = self.mark_requested_starting(&entry).await?;
                let caller = here.then_some(&entry.id);
                self.start_launches(daemon, start.into_iter().collect(), caller)
                    .await?;
                if entry.kind == QueueKind::Job {
                    daemon.job_admission().wake_jobs();
                }
            }
        }
        entry.state = QueueState::Starting;
        entry.position = None;
        Ok(entry)
    }

    /// Refuses `entry` while something blocks it: work it waits for, its
    /// setup or the hub's pool.
    async fn ensure_unblocked(&self, daemon: &dyn Daemon, entry: &QueueEntry) -> Result<()> {
        match self.blocker_readiness(daemon).await?.remove(&entry.id) {
            None | Some(Readiness::Ready) => Ok(()),
            Some(Readiness::Waiting(blocked_by)) => bail!(
                "{} is blocked by {}, which `shoal queue start` cannot skip",
                entry.name,
                blocked_by.join(" and ")
            ),
        }
    }

    /// Admit the restore `entry` of `execution`, whose wrapper restores its
    /// agent once every process of it is proven stopped.
    async fn grant_now(&self, entry: &QueueEntry, execution: &ExecutionId) -> Result<()> {
        ensure!(
            self.agent_queue.restore_links().contains(execution),
            "{} is still stopping; start it once its processes have stopped",
            entry.name
        );
        // The wrapper reads its grant once it sees the entry starting.
        self.agent_queue.grant_restore(execution, Grant::Queue);
        if let Err(error) = self.mark_requested_starting(entry).await {
            self.agent_queue.revoke_restore(execution);
            return Err(error);
        }
        Ok(())
    }

    /// Cancel the waiting entry `selector` names, or drop a failed launch.
    /// A cancelled restore leaves its agent stopped for `shoal resume`; a
    /// waiting wrapper is stopped as `shoal stop` stops it.
    pub async fn queue_remove(
        &self,
        daemon: &dyn Daemon,
        selector: &str,
        caller: &Caller,
    ) -> Result<QueueEntry> {
        let _gate = self.claim_admission().await?;
        let selected = self.selected_entry(daemon, selector, caller).await?;
        if selected.state == QueueState::Failed {
            let dropped = self.drop_failed_launch(&selected.id).await?;
            ensure!(dropped, "{} is no longer in the agent queue", selected.name);
            return Ok(selected);
        }
        let entry = self
            .waiting_entry(daemon, selector, caller, "; remove its workspace instead")
            .await?;
        if matches!(entry.kind, QueueKind::Command | QueueKind::SeedBuild) {
            let cancelled = (self.agent_queue).cancel_waiting(&entry.id, "cancelled in the queue");
            ensure!(cancelled, "{} is no longer waiting", entry.name);
            return Ok(entry);
        }
        let wrapper = self.waiting_wrapper(&entry).await?;
        if let Some(execution) = &wrapper {
            self.stop_waiting_wrapper(&entry, execution).await?;
        }
        // A stopped wrapper removes its entry as it finishes, which may come first.
        let deleted = match &entry.job {
            Some(job) => {
                let repository = entry.job_repository()?;
                (daemon
                    .job_admission()
                    .pass_over_job(&entry.id, repository, job))
                .await?
            }
            None => self.delete_waiting_entry(entry.id.clone()).await?,
        };
        ensure!(
            deleted || wrapper.is_some(),
            "{} is no longer waiting",
            entry.name
        );
        if wrapper.is_none() {
            self.name_cancelled_restore(&entry).await;
        }
        if let Some(space) = entry.space() {
            daemon.links().settle_agent(space);
        }
        Ok(entry)
    }

    /// Cancel the launches waiting or starting in `workspace_id`, returning
    /// them. The agent of a starting one then finds its start cancelled when
    /// it registers, which the queue gate orders after the cancel.
    pub async fn cancel_launches_in(
        &self,
        daemon: &dyn Daemon,
        workspace_id: &SpaceId,
    ) -> Result<Vec<QueueEntry>> {
        let _gate = self.claim_admission().await?;
        let id = workspace_id.to_owned();
        let cancelled = (self.store)
            .write(move |tx| delete_launches(tx, &id))
            .await?;
        if !cancelled.is_empty() {
            daemon.links().settle_agent(workspace_id);
        }
        Ok(cancelled)
    }

    /// [`Self::cancel_launches_in`] while the preparation of
    /// `workspace_id` waits, recording that it now waits for its stopped agent.
    /// The check and the cancellation share one transaction, so they exclude
    /// the preparation's release, which needs the launch it waits for. `None`
    /// once the preparation no longer waits.
    pub async fn cancel_launches_while_preparation_waits(
        &self,
        daemon: &dyn Daemon,
        workspace_id: &SpaceId,
    ) -> Result<Option<Vec<QueueEntry>>> {
        let _gate = self.claim_admission().await?;
        let (id, records) = (workspace_id.to_owned(), self.records.clone());
        let cancelled = (self.store)
            .write(move |tx| {
                if records
                    .setups()
                    .preparation_waits(&tx.read(), &id)?
                    .is_none()
                {
                    return Ok(None);
                }
                let cancelled = delete_launches(tx, &id)?;
                records.setups().note_preparation_stopped(tx, &id)?;
                Ok(Some(cancelled))
            })
            .await?;
        if cancelled
            .as_ref()
            .is_some_and(|cancelled| !cancelled.is_empty())
        {
            daemon.links().settle_agent(workspace_id);
        }
        Ok(cancelled)
    }

    /// The spaces, workspaces and chats, a launch waits or starts in.
    /// Requires the queue gate, which keeps them there until it is released.
    pub async fn launch_spaces(&self) -> Result<HashSet<SpaceId>> {
        self.store
            .read(|db| {
                Ok(db
                    .prepare(
                        "SELECT DISTINCT space_id FROM agent_queue
                         WHERE space_id IS NOT NULL AND kind=?1",
                    )?
                    .query_map(params![QueueKind::Launch], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await
    }

    /// Stop the wrapper of `execution` waiting for the restore `entry`, as
    /// `shoal stop` stops it, leaving its recovery record. A disconnected
    /// wrapper would queue the restore again once it reattaches, so it is
    /// refused.
    pub async fn stop_waiting_wrapper(
        &self,
        entry: &QueueEntry,
        execution: &ExecutionId,
    ) -> Result<()> {
        let connections = self.executions.connections().await;
        let request = StopRequest::queue_cancel();
        let stopped = (self.request_stop(&connections, execution, &request)).await?;
        drop(connections);
        if stopped {
            self.forget_agent_stop(execution).await;
            return Ok(());
        }
        // Names select nothing; a restore's workspace is known.
        let workspace = match entry.space() {
            Some(id) => self.shown_space(id).await.to_string(),
            None => entry.id.to_string(),
        };
        anyhow::bail!(
            "the agent of {} waits to reattach to the daemon; cancel its restore once it has, or stop it with shoal stop {workspace}",
            entry.name
        )
    }

    /// Delete the entry `id` if it still waits, returning whether it did.
    pub async fn delete_waiting_entry(&self, id: QueueEntryId) -> Result<bool> {
        let records = self.records.clone();
        (self.store)
            .write(move |tx| delete_waiting(tx, &*records, &id))
            .await
    }
}

/// Delete the entry `id` if it still waits, returning whether it did. The
/// preparation of the workspace a launch waited to open then waits for its
/// stopped agent.
pub fn delete_waiting(db: &Write<'_>, records: &dyn Records, id: &QueueEntryId) -> Result<bool> {
    let waits_in: Option<SpaceId> = db
        .query_row(
            "SELECT space_id FROM agent_queue WHERE id=?1 AND state=?2",
            params![id, QueueState::Queued],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let opens = match waits_in {
        Some(space) if shoal_store::spaces::is_workspace(&db.read(), &space)? => Some(space),
        _ => None,
    };
    let deleted = super::store::delete_entries(
        db,
        "DELETE FROM agent_queue WHERE id=?1 AND state=?2 RETURNING execution_id",
        params![id, QueueState::Queued],
    )?;
    if let (1, Some(workspace)) = (deleted, &opens) {
        records.setups().note_preparation_stopped(db, workspace)?;
    }
    Ok(deleted == 1)
}

/// Delete the launches waiting or starting in `workspace_id`, returning them
/// in queue order.
fn delete_launches(tx: &Write<'_>, workspace_id: &SpaceId) -> Result<Vec<QueueEntry>> {
    const LAUNCHES: &str = "FROM agent_queue WHERE space_id=?1 AND kind=?2";
    let selection = params![workspace_id, QueueKind::Launch];
    let launches = tx
        .prepare(&format!("SELECT {ENTRY_COLUMNS} {LAUNCHES} ORDER BY seq"))?
        .query_map(selection, queue_entry)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    tx.execute(&format!("DELETE {LAUNCHES}"), selection)?;
    Ok(launches)
}

/// `entry`, refused unless it waits; `starting` says what to do with one
/// that already starts.
fn waiting(entry: QueueEntry, starting: &str) -> Result<QueueEntry> {
    ensure!(
        entry.state != QueueState::Failed,
        "the start of {} failed; `shoal resume` queues it again",
        entry.name
    );
    ensure!(
        entry.state == QueueState::Queued,
        "{} is already starting{starting}",
        entry.name
    );
    Ok(entry)
}
