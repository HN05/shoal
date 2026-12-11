//! The claims that hold what an execution saved for one restore.
use anyhow::{Result, bail};
use shoal_daemon_base::claims::{ClaimId, ClaimKind, DaemonRun, Wanted, records as claims};
use shoal_daemon_base::signals::Wake;
use shoal_ids::execution_ids::ExecutionId;
use shoal_store::State;
use shoal_store::Write;

use super::{StoredSaved, read, update};
use crate::execution::recovery::SavedEntry;
use crate::follow_ups::FollowUps;
use shoal_ids::space_ids::SpaceId;

/// Claim what `execution` saved for a restore, for the daemon run `run`.
/// Refuses what a restore holds already, or what is gone.
pub fn claim(tx: &Write<'_>, run: &DaemonRun, execution: &ExecutionId) -> Result<SavedEntry> {
    let Some(saved) = read(&tx.state(), execution).cloned() else {
        bail!("what execution {execution} saved was already restored or discarded");
    };
    if saved.claim.is_some() {
        bail!("execution {execution}'s saved agent is already being restored");
    }
    // A claim on the execution that its row does not hold was left by a row
    // its space's removal took, which reopening the space saved again.
    if let Some(orphan) = claims::holder(&tx.state(), ClaimKind::SavedWork, execution.as_str()) {
        let _ = claims::release(tx, orphan);
    }
    let wanted = Wanted::exclusive(ClaimKind::SavedWork, [execution.as_str()]);
    let Some(claim) = claims::take(tx, run, &wanted) else {
        bail!("execution {execution}'s saved agent is already being restored");
    };
    let claimed = StoredSaved {
        claim: Some(claim),
        ..saved
    };
    let entry = claimed.entry();
    update(tx, claimed);
    Ok(entry)
}

/// The claims restores hold on what `executions` saved in `space`.
pub fn claims_in(state: &State, space: &SpaceId, executions: &[ExecutionId]) -> Vec<ClaimId> {
    (executions.iter())
        .filter_map(|execution| read(state, execution).filter(|saved| saved.space_id == *space))
        .filter_map(StoredSaved::claim)
        .collect()
}

/// The claims restores hold on what `executions` saved.
pub fn claims_in_any(state: &State, executions: &[ExecutionId]) -> Vec<ClaimId> {
    (executions.iter())
        .filter_map(|execution| claim_of(state, execution))
        .collect()
}

/// The claim a restore holds on what `execution`, which the daemon tracks
/// itself, saved.
pub fn claim_of(state: &State, execution: &ExecutionId) -> Option<ClaimId> {
    read(state, execution).and_then(StoredSaved::claim)
}

/// Release the claim a restore in the wrapper of `execution` holds on what
/// it saved, as the execution goes: its wrapper restores nothing more, even
/// one that disconnected before its restore started.
pub fn release_with_execution(tx: &Write<'_>, execution: &ExecutionId) -> Result<FollowUps> {
    let released = release(tx, execution)?;
    Ok(FollowUps::wake_if(released, Wake::Claims))
}

/// Release, with what they saved, the claims the restores of `executions`
/// hold.
pub(super) fn release_all(tx: &Write<'_>, executions: &[ExecutionId]) -> Result<FollowUps> {
    let mut released = false;
    for execution in executions {
        released |= release(tx, execution)?;
    }
    Ok(FollowUps::wake_if(released, Wake::Claims))
}

/// Release the claim a restore holds on what `execution` saved, clearing it
/// from the record at once so the rest of the write sees it free; whether
/// there was one.
fn release(tx: &Write<'_>, execution: &ExecutionId) -> Result<bool> {
    let Some(saved) = read(&tx.state(), execution).cloned() else {
        return Ok(false);
    };
    let Some(claim) = saved.claim else {
        return Ok(false);
    };
    update(
        tx,
        StoredSaved {
            claim: None,
            ..saved
        },
    );
    let _ = claims::release(tx, claim);
    Ok(true)
}

/// Refuse what `executions` saved while a restore holds any of it.
pub fn refuse_claimed(state: &State, executions: &[ExecutionId]) -> Result<()> {
    for execution in executions {
        if read(state, execution).is_some_and(|saved| saved.claim.is_some()) {
            bail!("execution {execution}'s saved agent is being restored");
        }
    }
    Ok(())
}
