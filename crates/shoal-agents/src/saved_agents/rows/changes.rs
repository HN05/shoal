use std::collections::BTreeMap;

use anyhow::Result;
use shoal_daemon_base::signals::Wake;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::executions::Restorer;
use shoal_protocol::model::RestartBrief;
use shoal_store::Write;

use super::claims::refuse_claimed;
use super::saving::{Restore, applied};
use super::{StoredSaved, read, update};
use crate::execution::recovery::SavedStage;
use crate::follow_ups::FollowUps;
use crate::saved_agents::cleared;
use crate::saved_agents::sessions::{continued, starts_fresh};
use crate::saved_agents::stored::{AgentDetails, SavedDetails};
use crate::terminal::detached_start_environment;
use shoal_core::env::Environment;

pub fn keep_turn(
    tx: &Write<'_>,
    execution: &ExecutionId,
    turn: shoal_protocol::state::AgentState,
) -> Result<FollowUps> {
    change_agent(tx, execution, |agent| {
        let unset = agent.turn.is_none();
        agent.turn = agent.turn.or(Some(turn));
        unset
    })
}

pub fn name_cancellation(
    tx: &Write<'_>,
    execution: &ExecutionId,
    cause: &EndCause,
) -> Result<FollowUps> {
    change_agent(tx, execution, |agent| {
        let changed = agent.cause.as_ref() != Some(cause);
        agent.cause = Some(cause.clone());
        changed
    })
}

/// Healthy readings admitted the restore already.
pub fn clear_load_mark(tx: &Write<'_>, execution: &ExecutionId) -> Result<FollowUps> {
    refuse_claimed(&tx.state(), std::slice::from_ref(execution))?;
    change_agent(tx, execution, |agent| std::mem::take(&mut agent.for_load))
}

pub fn change_permission(
    tx: &Write<'_>,
    execution: &ExecutionId,
    change: &shoal_protocol::config::permissions::PermissionChange,
) -> Result<FollowUps> {
    refuse_claimed(&tx.state(), std::slice::from_ref(execution))?;
    change_agent(tx, execution, |agent| {
        let narrowing = change.applied_to(agent.narrowing);
        let changed = narrowing != agent.narrowing;
        agent.narrowing = narrowing;
        changed
    })
}

/// Nothing reads the conversation a fresh start leaves behind from here on.
pub fn restart_with(
    tx: &Write<'_>,
    execution: &ExecutionId,
    brief: &RestartBrief,
) -> Result<FollowUps> {
    if brief.fresh {
        keep_cleared_session(tx, execution);
    }
    change_agent(tx, execution, |agent| {
        *agent = agent.clone().restarted_with(brief.clone());
        true
    })
}

fn keep_cleared_session(tx: &Write<'_>, execution: &ExecutionId) {
    let state = tx.state();
    let Some(saved) = read(&state, execution) else {
        return;
    };
    let Some(agent) = saved.agent() else {
        return;
    };
    let session = (agent.session.clone()).or_else(|| continued(&state, execution).session);
    if let Some(session) = session {
        let key = (&saved.space_id, execution);
        cleared::record(tx, key, &agent.agent, session);
    }
}

pub fn request_restore(
    tx: &Write<'_>,
    execution: &ExecutionId,
    environment: BTreeMap<String, String>,
) -> Result<(bool, FollowUps)> {
    set_restorer(tx, execution, Restore::Queue(environment))
}

/// The queue's pass adopts a restore the wrapper queued, and a wrapper that
/// finished took its restore with it. An agent with no known session to resume
/// is left to `shoal resume`.
pub fn leave_lost_wait_to_queue(
    tx: &Write<'_>,
    execution: &ExecutionId,
    inherited: &Environment,
) -> Result<FollowUps> {
    let state = tx.state();
    let waited = read(&state, execution).filter(|saved| saved.restorer == Restorer::Wrapper);
    let Some(agent) = waited.and_then(StoredSaved::agent) else {
        return Ok(FollowUps::default());
    };
    if shoal_store::agent_queue::of_execution(&state, execution).is_some() {
        return Ok(FollowUps::default());
    }
    let carried = continued(&state, execution);
    let resumable = agent.session.is_some()
        || carried.session.is_some()
        || starts_fresh(agent.restart.as_ref().or(carried.restart.as_ref()));
    let restore = match resumable {
        true => Restore::Queue(detached_start_environment(agent.origin.as_ref(), inherited)),
        false => Restore::User,
    };
    Ok(set_restorer(tx, execution, restore)?.1)
}

pub fn clear_restore_request(tx: &Write<'_>, execution: &ExecutionId) -> Result<FollowUps> {
    Ok(set_restorer(tx, execution, Restore::User)?.1)
}

fn set_restorer(
    tx: &Write<'_>,
    execution: &ExecutionId,
    restore: Restore,
) -> Result<(bool, FollowUps)> {
    let Some(saved) = read(&tx.state(), execution).cloned() else {
        return Ok((false, FollowUps::default()));
    };
    let SavedDetails::Agent(mut agent) = saved.details.clone() else {
        return Ok((false, FollowUps::default()));
    };
    if saved.stage == SavedStage::LastSession {
        return Ok((false, FollowUps::default()));
    }
    let restorer = applied(&mut agent, restore);
    if restorer == Restorer::User {
        agent.environment.clear();
    }
    let details = SavedDetails::Agent(agent);
    update(
        tx,
        StoredSaved {
            restorer,
            details,
            ..saved
        },
    );
    Ok((true, FollowUps::wake(Wake::Agents)))
}

/// The agent's wrapper reattached holding it paused, a pause the daemon that
/// sent the stop never heard. A record at another stage stays.
pub fn paused_unheard(tx: &Write<'_>, execution: &ExecutionId) -> Result<(bool, FollowUps)> {
    let stopping = read(&tx.state(), execution)
        .filter(|saved| saved.stage == SavedStage::Stopping)
        .cloned();
    let moved = stopping.is_some();
    if let Some(saved) = stopping {
        let stage = SavedStage::Stopped;
        update(tx, StoredSaved { stage, ..saved });
    }
    Ok((moved, FollowUps::wake_if(moved, Wake::Agents)))
}

/// A last session holds no heavy slot and nothing restores it on its own. An
/// agent a restore holds stays stopped.
pub fn keep_as_last_session(tx: &Write<'_>, execution: &ExecutionId) -> Result<(bool, FollowUps)> {
    let Some(saved) = read(&tx.state(), execution).cloned() else {
        return Ok((false, FollowUps::default()));
    };
    let SavedDetails::Agent(mut agent) = saved.details.clone() else {
        return Ok((false, FollowUps::default()));
    };
    if saved.claim.is_some() || saved.stage == SavedStage::LastSession {
        return Ok((false, FollowUps::default()));
    }
    agent.waiting = None;
    agent.environment.clear();
    agent.for_load = false;
    let kept = StoredSaved {
        stage: SavedStage::LastSession,
        restorer: Restorer::User,
        details: SavedDetails::Agent(agent),
        ..saved
    };
    update(tx, kept);
    Ok((true, FollowUps::wake(Wake::Agents)))
}

fn change_agent(
    tx: &Write<'_>,
    execution: &ExecutionId,
    change: impl FnOnce(&mut AgentDetails) -> bool,
) -> Result<FollowUps> {
    let Some(saved) = read(&tx.state(), execution).cloned() else {
        return Ok(FollowUps::default());
    };
    let SavedDetails::Agent(mut agent) = saved.details.clone() else {
        return Ok(FollowUps::default());
    };
    if !change(&mut agent) {
        return Ok(FollowUps::default());
    }
    let details = SavedDetails::Agent(agent);
    update(tx, StoredSaved { details, ..saved });
    Ok(FollowUps::wake(Wake::Agents))
}
