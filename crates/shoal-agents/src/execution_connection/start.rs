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

pub(super) struct Starting<'a> {
    pub(super) execution_id: &'a ExecutionId,
    pub(super) space: &'a Space,
    pub(super) agent: Option<StartingAgent<'a>>,
    pub(super) restored_record: bool,
    pub(super) restores_unclaimed: bool,
    pub(super) update_hold: Option<OwnedRwLockReadGuard<()>>,
}

pub(super) struct StartingAgent<'a> {
    pub(super) tracked: &'a TrackedAgent,
    pub(super) resumed_here: bool,
    pub(super) unqueued: bool,
    pub(super) source: Option<LaunchSource>,
}

struct Recorded {
    update_hold: OwnedRwLockReadGuard<()>,
    left: Vec<Origin>,
}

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
    let reports = match &agent {
        Some(agent) => reports_sessions(daemon, space, agent.tracked).await,
        None => false,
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
            reports,
            account: child.account.clone(),
        }),
    };
    record_child(daemon, agents, execution_id, &space.id, &child, takes).await?;
    if let Some(agent) = agent {
        record_agent_start(agents, daemon, execution_id, space, agent).await;
    }
    Ok(Recorded { update_hold, left })
}

/// Counted as reporting when its settings cannot be read, which at worst tells
/// it its task again.
async fn reports_sessions(daemon: &dyn Daemon, space: &Space, agent: &TrackedAgent) -> bool {
    match daemon.settings().space_settings(space).await {
        Ok(settings) => settings.integration(&agent.name).reports_sessions(),
        Err(error) => {
            crate::log!("integration of {} not read: {error:#}", agent.name);
            true
        }
    }
}

struct Takes {
    reopen: bool,
    restored_record: bool,
    narrowing: Option<shoal_protocol::config::permissions::PermissionsConfig>,
    unclaimed: bool,
    session: Option<SessionStart>,
}

struct SessionStart {
    restored: bool,
    /// The agent's hooks report the session it starts or resumes.
    reports: bool,
    account: Option<shoal_protocol::usage::Account>,
}

/// One transaction takes what the child restores with it: a crash leaves either
/// both or neither.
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
                    let started = (&space, &execution);
                    sessions::carry_restored(tx, started, &restored_from, session.reports)?;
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
