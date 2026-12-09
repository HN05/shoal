//! The CI jobs this machine's pooled claims hold room for, apart from the
//! jobs its runner starts or runs: a bid's, and a won job's until its entry
//! leaves the queue here, as `docs/design/queue.md#pooled-starts` says.
use std::{collections::HashSet, time::Duration};

use anyhow::Result;
use rusqlite::params;
use shoal_ids::space_ids::SpaceId;

use super::pooled::{ClaimStep, ClaimedWork, PoolClaim};
use crate::{
    Agents,
    capacity::{Activity, JobCost},
    daemon::Daemon,
    state::{QueueKind, QueueState},
};

/// A CI job a pooled claim holds room for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldJob {
    pub space: SpaceId,
    pub cost: JobCost,
    /// Whether the hub granted it this machine.
    pub won: bool,
}

impl HeldJob {
    /// What it does to measured memory: a bid reserves the job's expected
    /// memory as a job that just started, and a won job counts as a job
    /// whose memory the target set claims in its band.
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

/// The CI jobs `claims` hold room for, where the spaces of `waiting` hold
/// a job entry that waits in the queue here: a bid's, a won job's while
/// its claim records it, and one whose entry waits. Once admission takes
/// the entry, the job's own load counts it. A start's claim holds an
/// agent's slot instead.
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

/// The spaces whose job entry waits in the queue.
fn waiting_job_spaces(db: &rusqlite::Connection) -> Result<HashSet<SpaceId>> {
    let spaces = db
        .prepare(
            "SELECT space_id FROM agent_queue
             WHERE kind=?1 AND state=?2 AND space_id IS NOT NULL",
        )?
        .query_map(params![QueueKind::Job, QueueState::Queued], |row| {
            row.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(spaces)
}

impl Agents {
    /// The CI jobs this machine's pooled claims hold room for.
    pub async fn held_jobs(&self) -> Result<Vec<HeldJob>> {
        let records = self.records.clone();
        (self.store)
            .read(move |db| {
                let claims = records.pool().pool_claims(db.state());
                Ok(held_jobs(&claims, &waiting_job_spaces(db)?))
            })
            .await
    }

    /// The CI jobs in use: those this machine's runner starts or runs, and
    /// the `held` ones its pooled claims hold room for.
    pub async fn job_activities(
        &self,
        daemon: &dyn Daemon,
        held: &[HeldJob],
    ) -> Result<Vec<Activity>> {
        let mut jobs = daemon.jobs().job_activities().await?;
        jobs.extend(held.iter().map(HeldJob::activity));
        Ok(jobs)
    }
}

#[cfg(test)]
mod tests;
