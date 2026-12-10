//! The writers that forget what executions saved.
use anyhow::Result;
use shoal_daemon_base::signals::Wake;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use super::claims::release_all;
use super::{executions_in, read, remove};
use crate::execution::recovery::SavedStage;
use crate::follow_ups::FollowUps;

/// Forget the record of `execution` whose stop never reached the agent,
/// returning whether it did. A record saved once the agent stopped is kept.
pub fn discard_undelivered(tx: &Write<'_>, execution: &ExecutionId) -> Result<(bool, FollowUps)> {
    let undelivered =
        read(&tx.state(), execution).is_some_and(|saved| saved.stage == SavedStage::Stopping);
    let deleted = undelivered && remove(tx, execution);
    Ok((deleted, FollowUps::wake_if(deleted, Wake::Agents)))
}

/// Forget what `executions` saved in `space`, releasing the claims of the
/// restores that held it. What they saved in another space stays.
pub fn forget(tx: &Write<'_>, space: &SpaceId, executions: &[ExecutionId]) -> Result<FollowUps> {
    forget_all(tx, &executions_in(&tx.state(), space, executions))
}

/// Forget what `execution`, which the daemon tracks itself, saved,
/// releasing the claim of the restore that held it.
pub fn forget_tracked(tx: &Write<'_>, execution: &ExecutionId) -> Result<FollowUps> {
    forget_all(tx, std::slice::from_ref(execution))
}

fn forget_all(tx: &Write<'_>, executions: &[ExecutionId]) -> Result<FollowUps> {
    let mut follow_ups = release_all(tx, executions)?;
    for execution in executions {
        if remove(tx, execution) {
            follow_ups = follow_ups.and(FollowUps::wake(Wake::Agents));
        }
    }
    Ok(follow_ups)
}

/// Forget the space's last sessions that no restore holds: a new agent or
/// a finished assignment replaces them.
pub fn forget_last_sessions(tx: &Write<'_>, space: &SpaceId) -> Result<FollowUps> {
    let state = tx.state();
    let unclaimed = (super::of_space_records(&state, space).into_iter())
        .filter(|saved| saved.stage == SavedStage::LastSession && saved.claim.is_none());
    let mut deleted = false;
    for saved in unclaimed {
        deleted |= remove(tx, &saved.execution_id);
    }
    Ok(FollowUps::wake_if(deleted, Wake::Agents))
}
