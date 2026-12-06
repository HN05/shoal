//! Persist verified execution completion and setup readiness in one transaction.
use anyhow::Result;
use rusqlite::Connection;
use rusqlite::OptionalExtension;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use super::ExecutionKind;
use crate::Agents;
use crate::daemon::{Daemon, Records};
use crate::follow_ups::FollowUps;
use crate::log;
use crate::state::ExecutionState;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::approvals::Released;

/// What a verified completion recorded: the demo the execution ran, the
/// requests its chat released as no one attends them, and the space whose
/// agent it ran.
pub struct Completed {
    pub demo: Option<String>,
    pub released: Option<Released>,
    pub agent_space: Option<SpaceId>,
}

impl Agents {
    /// Record that the connected execution `id` reached `step` of its
    /// reported exit. A failure is logged, and the completion goes on: the
    /// step only says how far it got.
    pub async fn record_completion_step(&self, id: &ExecutionId, step: ExecutionState) {
        let record_id = id.to_owned();
        let recorded = (self.store)
            .write(move |tx| super::lifecycle::record_completion_step(tx, &record_id, step))
            .await;
        if let Err(error) = recorded {
            log!("execution {id} not recorded as {step}: {error:#}");
        }
    }

    /// Record the end of execution `id` of `kind`, which exited with
    /// `exit_code`, verified unless `issue` names what keeps its processes
    /// from being proven stopped.
    pub async fn record_execution_completion(
        &self,
        id: &ExecutionId,
        kind: ExecutionKind,
        exit_code: Option<i32>,
        issue: Option<String>,
    ) -> Result<(Completed, FollowUps)> {
        let end = self.execution_end(id, kind, exit_code, issue);
        let records = self.records.clone();
        self.store
            .write(move |tx| record_completion(tx, &*records, &end))
            .await
    }

    /// The end of execution `id` of `kind`, which exited with `exit_code`,
    /// for [`record_completion`] to record.
    pub fn execution_end(
        &self,
        id: &ExecutionId,
        kind: ExecutionKind,
        exit_code: Option<i32>,
        issue: Option<String>,
    ) -> ExecutionEnd {
        ExecutionEnd {
            id: id.to_owned(),
            kind,
            exit_code,
            issue,
            hosts: self.session_hosts.iter().map(|host| host.name()).collect(),
        }
    }

    /// Forget execution `id` of `kind`, whose wrapper never received its
    /// plan, so its command never ran. A setup leaves its preparing workspace
    /// failed with that, rather than with a setup failure.
    pub async fn cancel_execution(&self, id: &ExecutionId, kind: ExecutionKind) -> Result<()> {
        let connections = self.executions.connections().await;
        let (record_id, records) = (id.to_owned(), self.records.clone());
        let follow_ups = (self.store)
            .write(move |tx| {
                if kind == ExecutionKind::Setup {
                    record_setup_not_started(tx, &*records, &record_id)?;
                }
                record_execution_end(tx, &record_id, true)
            })
            .await?;
        self.follow_up(follow_ups);
        if connections.disconnect(id).await {
            self.follow_up(FollowUps::wake_queue());
        }
        Ok(())
    }

    pub async fn delete_execution_record(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
    ) -> Result<Option<String>> {
        let ended = id.to_owned();
        let hosts: Vec<_> = self.session_hosts.iter().map(|host| host.name()).collect();
        let records = self.records.clone();
        let (demo, agent_space, follow_ups) = self
            .store
            .write(move |tx| {
                let demo = crate::sessions::pending::record_demo(tx, &*records, &ended, &hosts)?;
                let agent_space = record_agent_end(tx, &*records, &ended)?;
                let follow_ups = record_execution_end(tx, &ended, true)?;
                let lost = crate::restarts::record::wrapper_lost(tx, &ended)?;
                Ok((demo, agent_space, follow_ups.and(lost)))
            })
            .await?;
        self.follow_up(follow_ups);
        if let Some(space) = &agent_space {
            daemon.links().settle_agent(space);
        }
        // A demo's viewer goes with it.
        daemon.viewers().end_viewer(id);
        Ok(demo)
    }
}

/// The end of an execution, as its completion records it.
pub struct ExecutionEnd {
    id: ExecutionId,
    kind: ExecutionKind,
    exit_code: Option<i32>,
    /// What keeps its processes from being proven stopped, if anything does.
    issue: Option<String>,
    /// The session hosts whose demo sessions its demo may have opened.
    hosts: Vec<shoal_core::sessions::HostName>,
}

/// Record `end`: a verified end forgets the execution, with the demo it ran
/// and the requests its chat's user decided, and an unverified one keeps it
/// as unknown. The turn its agent reported last goes into the recovery
/// record its stop saved first.
pub fn record_completion(
    tx: &Write<'_>,
    records: &dyn Records,
    end: &ExecutionEnd,
) -> Result<(Completed, FollowUps)> {
    let ExecutionEnd {
        id,
        kind,
        exit_code,
        issue,
        hosts,
    } = end;
    let complete = issue.is_none();
    let kept = crate::turn_state::keep_reported_turn(tx, id)?;
    if *kind == ExecutionKind::Setup {
        record_setup_result(tx, records, id, *exit_code, issue.as_deref())?;
    }
    let (demo, released, agent_space) = if complete {
        let demo = crate::sessions::pending::record_demo(tx, records, id, hosts)?;
        let released = release_attended_decisions(tx, records, id)?;
        (demo, released, record_agent_end(tx, records, id)?)
    } else {
        (None, None, None)
    };
    let follow_ups = record_execution_end(tx, id, complete)?;
    let completed = Completed {
        demo,
        released,
        agent_space,
    };
    Ok((completed, kept.and(follow_ups)))
}

/// Persist setup readiness and its diagnostic only for the preparing workspace
/// that owns this execution; verification failure never readies it.
fn record_setup_result(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &ExecutionId,
    exit_code: Option<i32>,
    issue: Option<&str>,
) -> Result<()> {
    let complete = issue.is_none();
    let code = exit_code.unwrap_or(1);
    let error = (!(complete && code == 0)).then(|| {
        let reason = issue.map_or(String::new(), |issue| format!("; {issue}"));
        if code == 0 {
            format!("setup command exited successfully (exit 0), but process verification is incomplete{reason}; stop its processes with shoal stop, then retry or skip setup")
        } else {
            format!("setup failed (exit {code}, processes stopped: {complete}){reason}; retry with shoal setup")
        }
    });
    match execution_space(tx, id)? {
        Some(workspace) => records.setups().end_setup(tx, &workspace, error.as_deref()),
        None => Ok(()),
    }
}

/// Fail the preparing workspace of setup execution `id`, which never ran.
fn record_setup_not_started(tx: &Write<'_>, records: &dyn Records, id: &ExecutionId) -> Result<()> {
    match execution_space(tx, id)? {
        Some(workspace) => records
            .setups()
            .end_setup(tx, &workspace, Some(SETUP_NOT_STARTED)),
        None => Ok(()),
    }
}

/// The space execution `id` runs in, while it is recorded.
fn execution_space(tx: &Connection, id: &ExecutionId) -> Result<Option<SpaceId>> {
    Ok(tx
        .query_row("SELECT space_id FROM executions WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?)
}

/// Why a workspace whose setup never ran is failed.
const SETUP_NOT_STARTED: &str =
    "setup did not start: its wrapper left before the daemon registered it; retry with shoal setup";

/// Release the requests the space of execution `id` decides when the user
/// attends that space, a chat, whose one execution is its agent: without
/// it no one is there to decide them.
fn release_attended_decisions(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &ExecutionId,
) -> Result<Option<Released>> {
    let space: Option<SpaceId> = tx
        .query_row("SELECT space_id FROM executions WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    match space {
        Some(space) if shoal_store::spaces::is_chat(tx, &space)? => {
            records.approvals().release_decided_by(tx, &space).map(Some)
        }
        _ => Ok(None),
    }
}

/// Record the end of agent execution `id` for its space, returning the
/// space; none for another execution.
fn record_agent_end(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &ExecutionId,
) -> Result<Option<SpaceId>> {
    let space = agent_execution_space(tx, id)?;
    if let Some(space) = &space {
        records.links().agent_ended(tx, space)?;
    }
    Ok(space)
}

/// The space whose agent execution `id` runs; none for another execution.
pub fn agent_execution_space(tx: &Connection, id: &ExecutionId) -> Result<Option<SpaceId>> {
    let execution = shoal_store::find_execution(tx, id)?;
    Ok(execution
        .filter(|execution| execution.agent.is_some())
        .map(|execution| execution.space_id))
}

/// Retain unverified executions for recovery; only verified completion deletes
/// the record, together with any demo it owns and the claim its restore
/// held, and a restart under way that no new wrapper continues. An unverified
/// end keeps the restart for the wrapper that reattaches. It wakes the
/// reconciliation of stopped agents, and an agent's end what watches agents.
fn record_execution_end(tx: &Write<'_>, id: &ExecutionId, complete: bool) -> Result<FollowUps> {
    let agent = agent_execution_space(tx, id)?.is_some();
    let mut follow_ups = FollowUps::default();
    if complete {
        super::lifecycle::forget(tx, id, None)?;
        follow_ups = crate::saved_agents::rows::release_with_execution(tx, id)?
            .and(crate::restarts::record::execution_ended(tx, id)?);
    } else {
        super::lifecycle::mark_unknown(tx, id)?;
    }
    let unknown = FollowUps::wake_if(!complete, Wake::ExecutionUnknown);
    Ok(follow_ups
        .and(unknown)
        .and(FollowUps::wake_if(agent, Wake::Agents)))
}
