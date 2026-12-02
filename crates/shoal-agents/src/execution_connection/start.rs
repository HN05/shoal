//! Recording the child a wrapper reports starting and acknowledging it, with
//! keepalives meanwhile, so the wrapper waits for a busy daemon instead of
//! stopping its child.
use std::path::PathBuf;

use anyhow::Result;
use shoal_core::sessions::Origin;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::executions::TrackedAgent;
use shoal_protocol::launches::LaunchSource;
use tokio::sync::OwnedRwLockReadGuard;

use super::{Controls, agent_event, keepalive::keeping_alive};
use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery::RecoveryClaim;
use crate::execution_recovery;
use crate::model::Space;
use crate::process::identity::Identity;
use crate::protocol::Control;
use shoal_daemon_base::events::{AgentEvent, EventKind};

/// The child a wrapper reported starting.
pub(super) struct StartedChild {
    pub(super) child: Option<Identity>,
    pub(super) group_id: u32,
    /// The child restores a saved agent.
    pub(super) restored: bool,
    /// The saved records it restores from, which the wrapper consumes once
    /// the start is acknowledged.
    pub(super) restored_from: Vec<PathBuf>,
}

/// The execution whose child started, as its connection knows it.
pub(super) struct Starting<'a> {
    pub(super) execution_id: &'a ExecutionId,
    pub(super) space: &'a Space,
    pub(super) agent: Option<StartingAgent<'a>>,
    /// The record the child restores from, claimed until its start is
    /// recorded.
    pub(super) restored_record: Option<RecoveryClaim>,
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
        update_hold,
    } = starting;
    // The started agent restored from the record, which goes while claimed:
    // the wrapper consumes it only once this start is acknowledged.
    if let Some(claim) = restored_record {
        execution_recovery::discard_handoff(agents, &space.id, execution_id);
        drop(claim);
    }
    let update_hold = match update_hold {
        Some(update_hold) => update_hold,
        None => agents.gates.owned_operation().await,
    };
    agents
        .record_execution_child(execution_id.clone(), child.child.clone(), child.group_id)
        .await?;
    // Before the wrapper consumes the records once acknowledged.
    agents
        .count_restored_oom_kills(&space.id, &child.restored_from)
        .await;
    let left = match agent {
        Some(agent) => {
            let left = (agents.left_places(&space.id, execution_id, &child.restored_from)).await;
            record_agent_start(agents, daemon, execution_id, space, agent, &child).await;
            left
        }
        None => Vec::new(),
    };
    agents
        .record_saved_without(&space.id, &child.restored_from)
        .await;
    Ok(Recorded { update_hold, left })
}

/// Record that `agent` started in `space` as the child of execution
/// `execution_id`: a new agent replaces the space's last sessions, and a
/// restored one carries its own over.
async fn record_agent_start(
    agents: &Agents,
    daemon: &dyn Daemon,
    execution_id: &ExecutionId,
    space: &Space,
    agent: StartingAgent<'_>,
    child: &StartedChild,
) {
    if !child.restored {
        agents.forget_last_sessions(&space.id).await;
    } else {
        agents.carry_restored_session(&space.id, execution_id, &child.restored_from);
        if !agent.resumed_here && agent.unqueued {
            // A restore the agent queue starts withdrew it when queued if
            // `shoal resume` asked for it.
            daemon.completions().reopen_for_resume(&space.id).await;
        }
    }
    agents.agent_started(execution_id).await;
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
