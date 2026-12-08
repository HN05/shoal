//! What the record of a waiting entry keeps once it starts, as an
//! admission pass reads it.
use std::collections::HashMap;

use shoal_daemon_base::run_usage::RunKey;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_schedule::scheduler::Ranked;

use super::{WaitKind, WaitRank, WaitReason, Waiter};
use crate::queue::limits::{Wake, Work};
use crate::queue::state::{MeasuredKind, OneShotWork, WaitingOneShot};
use crate::queue::store::QueuedRow;
use crate::queue::weight::Light;
use crate::state::QueueKind;

/// What held back an entry whose `work` the pass passed over without
/// naming why: an update a restore waits for, healthy readings that were
/// not `recovered`, or else nothing it names, such as the stagger.
pub fn unnamed_wait(work: Work, recovered: bool) -> WaitReason {
    match work {
        Work::Restore {
            wake: Wake::Update { due: false },
            ..
        } => WaitReason::Update,
        work if work.waits_for_recovery() && !recovered => WaitReason::Recovery,
        _ => WaitReason::Other,
    }
}

/// The rank the record of the entry `ranked` keeps once it starts.
pub fn wait_rank(ranked: Ranked) -> (QueueEntryId, WaitRank) {
    let rank = WaitRank {
        priority: ranked.rank.priority,
        tier: ranked.rank.tier,
        base: ranked.base,
        first: ranked.rank.first,
    };
    (ranked.id, rank)
}

/// What the record of each waiting entry, `queued` and `oneshots`, keeps
/// once it starts, as `light` reads its agents' weight.
pub fn waiters(
    queued: &[QueuedRow],
    oneshots: &[WaitingOneShot],
    light: &Light,
) -> HashMap<QueueEntryId, Waiter> {
    let rows = (queued.iter()).map(|row| (row.id.clone(), row_waiter(row, light.queued(row))));
    let runs = (oneshots.iter()).map(|oneshot| (oneshot.id.clone(), oneshot_waiter(oneshot)));
    rows.chain(runs).collect()
}

/// What the record of a waiting queue `row`, which starts a light agent or
/// not, keeps once it starts.
fn row_waiter(row: &QueuedRow, light: bool) -> Waiter {
    let kind = match row.kind {
        QueueKind::Launch => WaitKind::Launch,
        QueueKind::Restore => WaitKind::Restore,
        QueueKind::Job => WaitKind::Job,
        QueueKind::Command => WaitKind::Command,
        QueueKind::SeedBuild => WaitKind::SeedBuild,
    };
    Waiter {
        kind,
        repository: row.repository.clone(),
        space: row.workspace.clone(),
        run: row.job.as_ref().map(RunKey::ci_job),
        queued_at: row.queued_at,
        light,
    }
}

/// What the record of the waiting one-shot run `oneshot` keeps once it
/// starts.
fn oneshot_waiter(oneshot: &WaitingOneShot) -> Waiter {
    let serving = oneshot
        .serving
        .as_ref()
        .map(|serving| serving.space.clone());
    let (kind, space, run) = match &oneshot.work {
        OneShotWork::Review => (WaitKind::Review, serving, None),
        OneShotWork::Measured(measured) => match &measured.kind {
            MeasuredKind::Command(key) => (
                WaitKind::Command,
                serving,
                Some(RunKey::Command(key.clone())),
            ),
            MeasuredKind::SeedBuild(task) => (
                WaitKind::SeedBuild,
                Some(task.clone()),
                Some(RunKey::SeedBuild),
            ),
        },
    };
    Waiter {
        kind,
        repository: Some(oneshot.repository.clone()),
        space,
        run,
        queued_at: oneshot.requested_at,
        light: false,
    }
}

#[cfg(test)]
mod tests;
