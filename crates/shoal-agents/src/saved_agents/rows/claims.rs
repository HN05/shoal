//! The claims that hold what an execution saved for one restore.
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use shoal_daemon_base::claims::{ClaimId, ClaimKind, DaemonRun, Wanted, records as claims};
use shoal_daemon_base::signals::Wake;
use shoal_ids::execution_ids::ExecutionId;
use shoal_store::Write;

use super::{Saved, read};
use crate::execution::recovery::SavedEntry;
use crate::follow_ups::FollowUps;
use shoal_ids::space_ids::SpaceId;

/// Claim what `execution` saved for a restore, for the daemon run `run`.
/// Refuses what a restore holds already, or what is gone.
pub fn claim(tx: &Write<'_>, run: &DaemonRun, execution: &ExecutionId) -> Result<SavedEntry> {
    let Some(saved) = read(tx, execution)? else {
        bail!("what execution {execution} saved was already restored or discarded");
    };
    if saved.claim.is_some() {
        bail!("execution {execution}'s saved agent is already being restored");
    }
    let wanted = Wanted::exclusive(ClaimKind::SavedWork, [execution.as_str()]);
    let Some(claim) = claims::take(tx, run, &wanted)? else {
        bail!("execution {execution}'s saved agent is already being restored");
    };
    tx.execute(
        "UPDATE saved_work SET claim=?2 WHERE execution_id=?1",
        params![execution, claim],
    )?;
    Ok(Saved {
        claim: Some(claim),
        ..saved
    }
    .entry(execution.clone()))
}

/// The claims restores hold on what `executions` saved in `space`.
pub fn claims_in(
    db: &Connection,
    space: &SpaceId,
    executions: &[ExecutionId],
) -> Result<Vec<ClaimId>> {
    let mut held = Vec::new();
    for execution in executions {
        let saved = read(db, execution)?.filter(|saved| saved.space == *space);
        held.extend(saved.and_then(|saved| saved.claim));
    }
    Ok(held)
}

/// The claims restores hold on what `executions` saved.
pub fn claims_in_any(db: &Connection, executions: &[ExecutionId]) -> Result<Vec<ClaimId>> {
    let mut held = Vec::new();
    for execution in executions {
        held.extend(claim_of(db, execution)?);
    }
    Ok(held)
}

/// The claim a restore holds on what `execution`, which the daemon tracks
/// itself, saved.
pub fn claim_of(db: &Connection, execution: &ExecutionId) -> Result<Option<ClaimId>> {
    Ok(read(db, execution)?.and_then(|saved| saved.claim))
}

/// Release the claim a restore in the wrapper of `execution` holds on what
/// it saved, as the execution goes: its wrapper restores nothing more, even
/// one that disconnected before its restore started.
pub fn release_with_execution(tx: &Write<'_>, execution: &ExecutionId) -> Result<FollowUps> {
    let Some(claim) = claim_of(tx, execution)? else {
        return Ok(FollowUps::default());
    };
    let _ = claims::release(tx, claim)?;
    Ok(FollowUps::wake(Wake::Claims))
}

/// Release, with what they saved, the claims the restores of `executions`
/// hold.
pub(super) fn release_all(tx: &Write<'_>, executions: &[ExecutionId]) -> Result<FollowUps> {
    let mut released = false;
    for execution in executions {
        let claim: Option<ClaimId> = tx
            .query_row(
                "SELECT claim FROM saved_work WHERE execution_id=?1",
                [execution],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        if let Some(claim) = claim {
            let _ = claims::release(tx, claim)?;
            released = true;
        }
    }
    Ok(FollowUps::wake_if(released, Wake::Claims))
}

/// Refuse `executions` unless a restore holds what each saved in `space`.
pub fn refuse_unclaimed(
    db: &Connection,
    space: &SpaceId,
    executions: &[ExecutionId],
) -> Result<()> {
    for execution in executions {
        let saved = read(db, execution)?.filter(|saved| saved.space == *space);
        if !saved.is_some_and(|saved| saved.claim.is_some()) {
            bail!("no restore holds what execution {execution} saved in {space}");
        }
    }
    Ok(())
}

/// Refuse what `executions` saved while a restore holds any of it.
pub fn refuse_claimed(db: &Connection, executions: &[ExecutionId]) -> Result<()> {
    for execution in executions {
        if read(db, execution)?.is_some_and(|saved| saved.claim.is_some()) {
            bail!("execution {execution}'s saved agent is being restored");
        }
    }
    Ok(())
}
