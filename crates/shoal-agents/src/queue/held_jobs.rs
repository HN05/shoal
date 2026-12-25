use shoal_store::State;
use std::{collections::HashSet, time::Duration};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use super::pooled::{ClaimStep, ClaimedWork, PoolClaim};
use crate::{
    Agents,
    capacity::{Activity, JobCost},
    state::QueueKind,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldJob {
    pub space: SpaceId,
    pub cost: JobCost,
    pub won: bool,
}

impl HeldJob {
    /// A bid reserves the job's expected memory as a job that just started, and
    /// a won job counts as a job whose memory the target set claims in its
    /// band.
    pub fn activity(&self) -> Activity {
        match self.won {
            false => Activity::Job {
                age: Duration::ZERO,
                cost: self.cost,
                memory: None,
                outlasting: None,
            },
            true => Activity::GrantedJob,
        }
    }
}

/// Once admission takes a job's entry, the job's own load counts it. A start's
/// claim holds an agent's slot instead.
pub fn held_jobs(claims: &[PoolClaim], waiting: &HashSet<SpaceId>) -> Vec<HeldJob> {
    (claims.iter())
        .filter_map(|claim| {
            let ClaimedWork::Job(cost) = claim.work else {
                return None;
            };
            let holds = claim.step != ClaimStep::Recorded || waiting.contains(&claim.space);
            holds.then(|| HeldJob {
                space: claim.space.clone(),
                cost,
                won: claim.won(),
            })
        })
        .collect()
}

fn waiting_job_spaces(state: &State) -> HashSet<SpaceId> {
    (shoal_store::agent_queue::all(state).into_iter())
        .filter(|entry| entry.kind() == QueueKind::Job)
        .filter(|entry| entry.state == shoal_store::agent_queue::EntryState::Queued)
        .filter_map(|entry| entry.space_id.clone())
        .collect()
}

impl Agents {
    pub async fn held_jobs(&self) -> Result<Vec<HeldJob>> {
        let state = self.store.state();
        let claims = self.records.pool().pool_claims(&state);
        Ok(held_jobs(&claims, &waiting_job_spaces(&state)))
    }
}

#[cfg(test)]
mod tests;
