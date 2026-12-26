//! Persist verified execution completion and setup readiness in one transaction.
use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::{State, Write};

use super::ExecutionKind;
use crate::Agents;
use crate::daemon::{Daemon, Records};
use crate::follow_ups::{Call, FollowUps};
use crate::log;
use crate::restarts::failures::Failures;
use crate::state::ExecutionState;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::approvals::Released;

#[must_use]
#[derive(Debug, PartialEq)]
pub struct Completed {
    pub(crate) before_disconnect: FollowUps,
    pub(crate) wakes: FollowUps,
    pub(crate) after_disconnect: FollowUps,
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
    ) -> Result<Completed> {
        let end = self.execution_end(id, kind, exit_code, issue);
        let failures = self.restarts.failures.clone();
        let records = self.records.clone();
        self.store
            .write(move |tx| record_completion(tx, (&*records, &failures), &end))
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
    /// failed with that, rather than with a setup failure. When the store
    /// refuses that, the execution still loses its connection and the agent
    /// it tracks, and its record waits for the next daemon to reconcile it.
    pub async fn cancel_execution(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        kind: ExecutionKind,
    ) -> Result<()> {
        let connections = self.executions.connections().await;
        let (record_id, records) = (id.to_owned(), self.records.clone());
        let failures = self.restarts.failures.clone();
        let ended = (self.store)
            .write(move |tx| {
                if kind == ExecutionKind::Setup {
                    record_setup_not_started(tx, &*records, &record_id)?;
                }
                record_execution_end(tx, &record_id, true, &failures)
            })
            .await;
        let follow_ups = match ended {
            Ok(follow_ups) => follow_ups,
            Err(error) => {
                if connections.disconnect(id).await {
                    self.follow_up(daemon, FollowUps::wake_queue()).await;
                }
                return Err(error);
            }
        };
        self.follow_up(daemon, follow_ups).await;
        if connections.disconnect(id).await {
            self.follow_up(daemon, FollowUps::wake_queue()).await;
        }
        Ok(())
    }

    pub async fn delete_execution_record(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
    ) -> Result<()> {
        let ended = id.to_owned();
        let hosts: Vec<_> = self.session_hosts.iter().map(|host| host.name()).collect();
        let records = self.records.clone();
        let failures = self.restarts.failures.clone();
        let follow_ups = self
            .store
            .write(move |tx| delete_execution(tx, (&*records, &failures), &ended, &hosts))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }
}

fn delete_execution(
    tx: &Write<'_>,
    (records, failures): (&dyn Records, &Failures),
    id: &ExecutionId,
    hosts: &[shoal_terminal::sessions::HostName],
) -> Result<FollowUps> {
    let demo = crate::sessions::pending::record_demo(tx, records, id, hosts)?;
    let agent_space = record_agent_end(tx, records, id)?;
    let ended = record_execution_end(tx, id, true, failures)?;
    let lost = crate::restarts::record::wrapper_lost(tx, id, failures)?;
    let mut effects = ended.and(lost);
    if let Some(space) = &agent_space {
        effects = effects.and(FollowUps::settle(space));
    }
    effects = effects
        .and(FollowUps::call(Call::EndViewer(id.clone())))
        .and(FollowUps::close_demo(demo));
    if let Some(space) = agent_space {
        effects = effects.and(FollowUps::call(Call::RecordExit(space)));
    }
    Ok(effects)
}

/// The end of an execution, as its completion records it.
pub struct ExecutionEnd {
    id: ExecutionId,
    kind: ExecutionKind,
    exit_code: Option<i32>,
    /// What keeps its processes from being proven stopped, if anything does.
    issue: Option<String>,
    /// The session hosts whose demo sessions its demo may have opened.
    hosts: Vec<shoal_terminal::sessions::HostName>,
}

/// Record `end`: a verified end forgets the execution, with the demo it ran
/// and the requests its chat's user decided, and an unverified one keeps it
/// as unknown. The turn its agent reported last goes into the recovery
/// record its stop saved first.
pub fn record_completion(
    tx: &Write<'_>,
    (records, failures): (&dyn Records, &Failures),
    end: &ExecutionEnd,
) -> Result<Completed> {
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
    let follow_ups = record_execution_end(tx, id, complete, failures)?;
    let mut before_disconnect = FollowUps::default();
    if let Some(released) = released {
        before_disconnect = FollowUps::call(Call::PassOn(released));
    }
    if let Some(space) = agent_space {
        before_disconnect = before_disconnect
            .and(FollowUps::settle(&space))
            .and(FollowUps::call(Call::ReleaseEnded(space)));
    }
    let wakes = kept.and(follow_ups);
    let after_disconnect =
        FollowUps::close_demo(demo).and(FollowUps::call(Call::WakeRunner(id.clone())));
    Ok(Completed {
        before_disconnect,
        wakes,
        after_disconnect,
    })
}

/// Persist setup readiness and its diagnostic only for the preparing worktree
/// this execution runs in; verification failure never readies it.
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
    match execution_worktree(&tx.state(), id) {
        Some(worktree) => records.setups().end_setup(tx, &worktree, error.as_deref()),
        None => Ok(()),
    }
}

/// Fail the preparing worktree of setup execution `id`, which never ran.
fn record_setup_not_started(tx: &Write<'_>, records: &dyn Records, id: &ExecutionId) -> Result<()> {
    match execution_worktree(&tx.state(), id) {
        Some(worktree) => records
            .setups()
            .end_setup(tx, &worktree, Some(SETUP_NOT_STARTED)),
        None => Ok(()),
    }
}

/// The worktree execution `id` runs in, while it is recorded.
fn execution_worktree(state: &State, id: &ExecutionId) -> Option<WorktreeId> {
    shoal_store::executions::get(state, id)?
        .details
        .worktree_id
        .clone()
}

/// The space execution `id` runs in, while it is recorded.
fn execution_space(state: &State, id: &ExecutionId) -> Option<SpaceId> {
    shoal_store::executions::get(state, id).map(|execution| execution.space_id.clone())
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
    match execution_space(&tx.state(), id) {
        Some(space) if shoal_store::spaces::is_chat(&tx.state(), &space) => {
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
    let space = agent_execution_space(&tx.state(), id)?;
    if let Some(space) = &space {
        records.links().agent_ended(tx, space)?;
    }
    Ok(space)
}

/// The space whose agent execution `id` runs; none for another execution.
pub fn agent_execution_space(state: &State, id: &ExecutionId) -> Result<Option<SpaceId>> {
    let execution = shoal_store::find_execution(state, id)?;
    Ok(execution
        .filter(|execution| execution.agent.is_some())
        .map(|execution| execution.space_id))
}

/// Retain unverified executions for recovery; only verified completion deletes
/// the record, together with any demo it owns and the claim its restore
/// held, and a restart under way that no new wrapper continues. An unverified
/// end keeps the restart for the wrapper that reattaches. It wakes the
/// reconciliation of stopped agents, and an agent's end what watches agents.
fn record_execution_end(
    tx: &Write<'_>,
    id: &ExecutionId,
    complete: bool,
    failures: &Failures,
) -> Result<FollowUps> {
    let agent = agent_execution_space(&tx.state(), id)?.is_some();
    let mut follow_ups = FollowUps::default();
    if complete {
        super::lifecycle::forget(tx, id, None)?;
        follow_ups = crate::saved_agents::rows::release_with_execution(tx, id)?
            .and(crate::restarts::record::execution_ended(tx, id, failures)?);
    } else {
        super::lifecycle::mark_unknown(tx, id)?;
    }
    let unknown = FollowUps::wake_if(!complete, Wake::ExecutionUnknown);
    Ok(follow_ups
        .and(unknown)
        .and(FollowUps::wake_if(agent, Wake::Agents)))
}

#[cfg(test)]
mod tests;
