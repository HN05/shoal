//! Recording the child a wrapper reports starting and acknowledging it, with
//! keepalives meanwhile, so the wrapper waits for a busy daemon instead of
//! stopping its child.
use anyhow::{Result, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::TrackedAgent;
use shoal_protocol::launches::LaunchSource;
use shoal_terminal::sessions::Origin;
use tokio::sync::OwnedRwLockReadGuard;

use super::{Controls, agent_event, keepalive::keeping_alive};
use crate::Agents;
use crate::daemon::Daemon;
use crate::executions::decide::StartedChild;
use crate::follow_ups::FollowUps;
use crate::model::Space;
use crate::protocol::Control;
use shoal_daemon_base::events::{AgentEvent, EventKind};

/// The execution whose child started, as its connection knows it.
pub(super) struct Starting<'a> {
    pub(super) execution_id: &'a ExecutionId,
    pub(super) space: &'a Space,
    pub(super) agent: Option<StartingAgent<'a>>,
    /// The daemon claimed the record the child restores from until its
    /// start is recorded.
    pub(super) restored_record: bool,
    /// Its caller may restore the space's stopped agents, so the start takes
    /// what it restores that no claim holds.
    pub(super) restores_unclaimed: bool,
    /// The daemon update hold the connection kept for the start, if any.
    pub(super) update_hold: Option<OwnedRwLockReadGuard<()>>,
}

/// The tracked agent a started child runs.
pub(super) struct StartingAgent<'a> {
    pub(super) tracked: &'a TrackedAgent,
    /// The daemon resumed the stopped agent the child restores.
    pub(super) resumed_here: bool,
    /// `shoal resume` started the wrapper rather than the agent queue.
    pub(super) unqueued: bool,
    /// What made the launch, which the agent's start records.
    pub(super) source: Option<LaunchSource>,
}

/// What recording a start leaves for after its acknowledgement.
struct Recorded {
    update_hold: OwnedRwLockReadGuard<()>,
    /// The places the restored agent left, which close once it runs here.
    left: Vec<Origin>,
}

/// Record the start of `child`, sending the wrapper keepalives over
/// `controls` until it is recorded, then acknowledge it.
pub(super) async fn acknowledge(
    agents: &Agents,
    daemon: &dyn Daemon,
    controls: &Controls,
    starting: Starting<'_>,
    child: StartedChild,
) -> Result<()> {
    let space = starting.space;
    let recording = record(agents, daemon, starting, child);
    let (recorded, _) = keeping_alive(recording, controls).await;
    let Recorded { update_hold, left } = recorded?;
    controls.send(&Control::Started).await?;
    // A slow host close holds back no daemon update; a stop that arrives
    // meanwhile waits in `stop` until it returns.
    drop(update_hold);
    agents.close_left_places(daemon, &space.id, left).await;
    Ok(())
}

/// Record the start of `child` for the execution `starting` names.
async fn record(
    agents: &Agents,
    daemon: &dyn Daemon,
    starting: Starting<'_>,
    child: StartedChild,
) -> Result<Recorded> {
    let Starting {
        execution_id,
        space,
        agent,
        restored_record,
        restores_unclaimed,
        update_hold,
    } = starting;
    let update_hold = match update_hold {
        Some(update_hold) => update_hold,
        None => agents.gates.owned_operation().await,
    };
    // Before the start takes the saved agents they ran in.
    let left = match agent {
        Some(_) => (agents.left_places(&space.id, execution_id, &child.restored_from)).await,
        None => Vec::new(),
    };
    let takes = Takes {
        reopen: child.restored
            && agent
                .as_ref()
                .is_some_and(|agent| !agent.resumed_here && agent.unqueued),
        restored_record,
        narrowing: agent.as_ref().map(|agent| agent.tracked.narrowing),
        // What no claim holds goes only to an agent's restore, which says
        // what permissions it runs with.
        unclaimed: restores_unclaimed && agent.is_some(),
        session: agent.as_ref().map(|_| SessionStart {
            restored: child.restored,
            account: child.account.clone(),
        }),
    };
    record_child(daemon, agents, execution_id, &space.id, &child, takes).await?;
    if let Some(agent) = agent {
        record_agent_start(agents, daemon, execution_id, space, agent).await;
    }
    Ok(Recorded { update_hold, left })
}

/// What a start takes besides the saved agents it restores.
struct Takes {
    reopen: bool,
    /// The record its waiting wrapper restored from.
    restored_record: bool,
    /// The permissions its agent runs with, which what it restores must
    /// still have.
    narrowing: Option<shoal_protocol::config::permissions::PermissionsConfig>,
    /// It takes what it restores that no claim holds, which its caller may
    /// restore.
    unclaimed: bool,
    session: Option<SessionStart>,
}

struct SessionStart {
    restored: bool,
    account: Option<shoal_protocol::usage::Account>,
}

/// Record `child` as the child of `execution`, in the transaction that
/// takes what it restores in `space`, as `docs/design/agent-lifecycle.md`
/// says: a crash leaves either both or neither.
async fn record_child(
    daemon: &dyn Daemon,
    agents: &Agents,
    execution: &ExecutionId,
    space: &SpaceId,
    child: &StartedChild,
    takes: Takes,
) -> Result<()> {
    use crate::saved_agents::{rows, sessions};
    // An agent that already runs starts even where its completion stays.
    let reopening = match takes.reopen {
        true => (daemon.completions().prepare_reopen(space).await)
            .inspect_err(|error| crate::log!("completion of {space} not withdrawn: {error:#}"))
            .ok(),
        false => None,
    };
    let reopened = (reopening.as_ref()).and_then(|reopening| reopening.space.clone());
    let (records, completions) = (agents.records.clone(), agents.completions.clone());
    let (execution, space) = (execution.clone(), space.clone());
    let (identity, group_id) = (child.child.clone(), child.group_id);
    let restored_from = child.restored_from.clone();
    let (killed, follow_ups, after_reset) = (agents.store)
        .write(move |tx| {
            crate::executions::record_child(tx, &*records, &execution, identity, group_id)?;
            let named = restored_from.len();
            let restored_from = rows::restored_by_start(
                &tx.state(),
                &space,
                &restored_from,
                (takes.narrowing.as_ref(), takes.unclaimed),
            )?;
            // Another restore's start took it first, as two resumes can once
            // a daemon restart released the claim the first held.
            ensure!(
                named == 0 || !restored_from.is_empty(),
                "another restore took what this one restores"
            );
            let mut killed = false;
            for restored in &restored_from {
                killed |= crate::oom_kills::count_saved_kill(tx, &space, restored)?;
            }
            let mut follow_ups = FollowUps::default();
            if takes.restored_record {
                follow_ups = follow_ups.and(rows::forget_tracked(tx, &execution)?);
            }
            if let Some(session) = takes.session {
                records
                    .usage()
                    .account_reported(tx, &space, &execution, session.account);
                if session.restored {
                    sessions::carry_restored(tx, (&space, &execution), &restored_from)?;
                } else {
                    follow_ups = follow_ups.and(rows::forget_last_sessions(tx, &space)?);
                }
            }
            let after_reset = crate::reopening::reopen(tx, &*completions, reopened.as_ref())?;
            Ok((
                killed,
                follow_ups.and(rows::forget(tx, &space, &restored_from)?),
                after_reset,
            ))
        })
        .await?;
    drop(reopening);
    agents.follow_up(daemon, follow_ups).await;
    if killed {
        agents.overload_recovery.reset();
    }
    agents.follow_up(daemon, after_reset).await;
    Ok(())
}

/// Record that `agent` started in `space` as the child of execution
/// `execution_id`.
async fn record_agent_start(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution_id: &ExecutionId,
    space: &Space,
    agent: StartingAgent<'_>,
) {
    agents.agent_started(daemon, execution_id).await;
    let started = AgentEvent {
        source: agent.source,
        ..agent_event(agent.tracked, execution_id, None)
    };
    (shoal_daemon_base::events::record_agent(
        &agents.store,
        &space.id,
        EventKind::AgentStarted,
        started,
    ))
    .await;
}
