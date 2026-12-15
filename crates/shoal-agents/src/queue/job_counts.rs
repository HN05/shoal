//! What admission counts CI jobs at. A job under a jobserver counts by its
//! jobs, as `docs/design/queue.md#concurrency` says.
use std::collections::HashMap;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{byte_counts::ByteCount, model::RunningBuild};

use super::concurrency::{Build, Controlled, PerJob};
use super::held_jobs::HeldJob;
use super::state::JobRun;
use super::timeline;
use crate::{
    Agents,
    capacity::{Activity, JobCost, cores},
    daemon::Daemon,
};

/// A CI job this machine's runner starts or runs, in `space` once claimed.
#[derive(Debug, Clone, PartialEq)]
pub struct JobActivity {
    pub space: Option<SpaceId>,
    pub activity: Activity,
}

/// The CI jobs in use, and those among them whose jobs the daemon grants.
#[derive(Debug, Default)]
pub struct JobsInUse {
    pub activities: Vec<Activity>,
    pub controlled: Vec<(Build, Controlled)>,
}

impl Agents {
    /// The CI jobs in use: those this machine's runner starts or runs, and
    /// the `held` ones its pooled claims hold room for.
    pub async fn job_activities(&self, daemon: &dyn Daemon, held: &[HeldJob]) -> Result<JobsInUse> {
        let mut jobs = JobsInUse::default();
        for job in daemon.jobs().job_activities().await? {
            let controlled = self.controlled_job(&job);
            jobs.activities
                .push(counted(job.activity, controlled.as_ref()));
            jobs.controlled.extend(
                controlled
                    .zip(job.space)
                    .map(|(controlled, space)| (Build::Job(space), controlled)),
            );
        }
        jobs.activities.extend(held.iter().map(HeldJob::activity));
        Ok(jobs)
    }

    /// The running CI jobs, each with what admission reserves for it: what
    /// it counts the job at less what the job holds.
    pub async fn running_job_builds(&self, daemon: &dyn Daemon) -> Result<Vec<RunningBuild>> {
        let counted: HashMap<SpaceId, u64> = (daemon.jobs().job_activities().await?)
            .into_iter()
            .filter_map(|job| {
                let controlled = self.controlled_job(&job);
                let activity = counted(job.activity, controlled.as_ref());
                let Activity::Job { cost, .. } = self.agent_queue.cap().activity(activity) else {
                    return None;
                };
                Some((job.space?, cost.memory()?))
            })
            .collect();
        let mut running = daemon.jobs().running_builds().await?;
        for build in &mut running {
            if let Some(counted) = counted.get(&build.space_id) {
                let holds = build.reservation.holds.0;
                build.reservation.reserves = ByteCount(counted.saturating_sub(holds));
            }
        }
        Ok(running)
    }

    fn controlled_job(&self, job: &JobActivity) -> Option<Controlled> {
        let Activity::Job {
            age, cost, memory, ..
        } = job.activity
        else {
            return None;
        };
        let run = JobRun {
            per_job: PerJob::of_job(&cost, cores())?,
            using: memory.unwrap_or_default(),
            ends_in: timeline::remaining(cost.estimate?.runs_for(), age),
        };
        self.agent_queue.controlled_job(job.space.as_ref()?, run)
    }
}

/// `activity` as admission counts it: a job by its jobs where it runs
/// under a jobserver, `controlled`, at one job while it starts under one,
/// else at its whole estimate. A job the daemon has yet to hear from after
/// a restart may run many jobs, as its earlier grant let it.
fn counted(activity: Activity, controlled: Option<&Controlled>) -> Activity {
    let Activity::Job {
        age,
        cost,
        memory,
        outlasting,
    } = activity
    else {
        return activity;
    };
    let starting = age.is_zero();
    let counted = match (controlled, PerJob::of_job(&cost, cores())) {
        (Some(controlled), _) => controlled.expected(),
        (None, Some(per_job)) if starting => per_job.expected(1, 0, 0),
        (None, _) => return activity,
    };
    Activity::Job {
        age,
        cost: counted_at(cost, counted),
        memory,
        outlasting,
    }
}

/// What admission counts a waiting CI job at: one job where it will run
/// under a jobserver, since it grows from there, else its whole estimate.
pub fn waiting_job_cost(cost: JobCost) -> JobCost {
    match PerJob::of_job(&cost, cores()) {
        Some(per_job) => counted_at(cost, per_job.expected(1, 0, 0)),
        None => cost,
    }
}

/// `cost` counted at `memory` bytes, its margin and duration kept.
fn counted_at(cost: JobCost, memory: u64) -> JobCost {
    let estimate =
        (cost.estimate).map(|estimate| shoal_protocol::runs::Estimate { memory, ..estimate });
    JobCost { estimate, ..cost }
}

#[cfg(test)]
mod tests;
