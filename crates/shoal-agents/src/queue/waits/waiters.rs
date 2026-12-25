use std::collections::{HashMap, HashSet};

use shoal_daemon_base::run_usage::RunKey;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_schedule::scheduler::Ranked;

use super::{WaitKind, WaitRank, WaitReason, Waiter};
use crate::queue::limits::{Wake, Work};
use crate::queue::state::{MeasuredKind, OneShotWork, WaitingOneShot};
use crate::queue::store::QueuedRow;
use crate::queue::weight::Light;
use crate::state::QueueKind;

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

pub fn wait_rank(ranked: Ranked) -> (QueueEntryId, WaitRank) {
    let rank = WaitRank {
        priority: ranked.rank.priority,
        tier: ranked.rank.tier,
        base: ranked.base,
    };
    (ranked.id, rank)
}

pub fn waiters(
    queued: &[QueuedRow],
    oneshots: &[WaitingOneShot],
    light: &Light,
    pooled: &HashSet<SpaceId>,
) -> HashMap<QueueEntryId, Waiter> {
    let rows = (queued.iter()).map(|row| {
        let from_pool = (row.workspace.as_ref()).is_some_and(|space| pooled.contains(space));
        (
            row.id.clone(),
            row_waiter(row, light.queued(row), from_pool),
        )
    });
    let runs = (oneshots.iter()).map(|oneshot| (oneshot.id.clone(), oneshot_waiter(oneshot)));
    rows.chain(runs).collect()
}

fn row_waiter(row: &QueuedRow, light: bool, pooled: bool) -> Waiter {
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
        pooled,
    }
}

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
            MeasuredKind::SeedBuild { space, cache } => (
                WaitKind::SeedBuild,
                Some(space.clone()),
                Some(RunKey::SeedBuild {
                    cache: cache.clone(),
                }),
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
        pooled: false,
    }
}

#[cfg(test)]
mod tests;
