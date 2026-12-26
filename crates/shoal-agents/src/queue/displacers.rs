use std::collections::HashMap;

use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::runs::DisplacingWork;

use super::pooled::{ClaimedWork, PoolClaim, PooledOffer, entry_id};
use super::state::{MeasuredKind, OneShotWork, WaitingOneShot};
use super::store::QueuedRow;
use crate::state::QueueKind;

/// A waiting entry's kind of work, and the space it works in where it
/// names one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taker {
    pub work: DisplacingWork,
    pub space: Option<SpaceId>,
}

/// What each of the `queued` entries, `oneshots`, `pooled` offers and
/// this machine's `claims` of pooled tasks is.
pub fn takers(
    queued: &[QueuedRow],
    oneshots: &[WaitingOneShot],
    pooled: &[PooledOffer],
    claims: &[PoolClaim],
) -> HashMap<QueueEntryId, Taker> {
    let queued = queued.iter().map(|row| (row.id.clone(), queued_taker(row)));
    let oneshots = (oneshots.iter()).map(|oneshot| (oneshot.id.clone(), oneshot_taker(oneshot)));
    let pooled = pooled
        .iter()
        .map(|offer| (offer.entry_id(), pooled_taker(offer)));
    let claimed = (claims.iter()).map(|claim| (entry_id(&claim.space), claimed_taker(claim)));
    queued
        .chain(oneshots)
        .chain(pooled)
        .chain(claimed)
        .collect()
}

/// A pooled start, or a pooled CI job, of the space it records.
fn pooled_taker(offer: &PooledOffer) -> Taker {
    let work = match offer.job {
        Some(_) => DisplacingWork::CiJob,
        None => DisplacingWork::Agent,
    };
    Taker {
        work,
        space: Some(offer.space.clone()),
    }
}

/// A pooled task this machine bid for or won, which claims memory under
/// its pooled ID while its space is yet to queue its launch or job.
fn claimed_taker(claim: &PoolClaim) -> Taker {
    let work = match claim.work {
        ClaimedWork::Job(_) => DisplacingWork::CiJob,
        ClaimedWork::Start | ClaimedWork::LightStart => DisplacingWork::Agent,
    };
    Taker {
        work,
        space: Some(claim.space.clone()),
    }
}

fn queued_taker(row: &QueuedRow) -> Taker {
    let work = match row.kind {
        QueueKind::Job => DisplacingWork::CiJob,
        QueueKind::Command => DisplacingWork::Command,
        QueueKind::SeedBuild => DisplacingWork::SeedBuild,
        QueueKind::Launch | QueueKind::Restore => DisplacingWork::Agent,
    };
    Taker {
        work,
        space: row.workspace.clone(),
    }
}

fn oneshot_taker(oneshot: &WaitingOneShot) -> Taker {
    let serving = oneshot
        .serving
        .as_ref()
        .map(|serving| serving.space.clone());
    match &oneshot.work {
        OneShotWork::Review => Taker {
            work: DisplacingWork::Agent,
            space: serving,
        },
        OneShotWork::Measured(measured) => match &measured.kind {
            MeasuredKind::Command(_) => Taker {
                work: DisplacingWork::Command,
                space: serving,
            },
            MeasuredKind::SeedBuild { space, .. } => Taker {
                work: DisplacingWork::SeedBuild,
                space: Some(space.clone()),
            },
        },
    }
}

#[cfg(test)]
mod tests;
