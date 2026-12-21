//! What admission counts CI jobs at. A job under a jobserver counts by its
//! jobs, as `docs/design/queue.md#concurrency` says.
use std::collections::HashMap;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    byte_counts::ByteCount,
    model::{CountedAt, RunningBuild},
    rank::Band,
};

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
    /// The band it ranked in as admission let it start, once claimed: the
    /// stop order ranks no running job.
    pub band: Option<Band>,
}

/// The CI jobs in use, and those among them whose jobs the daemon grants.
#[derive(Debug, Default)]
pub struct JobsInUse {
    pub activities: Vec<Activity>,
    pub controlled: Vec<(Build, Controlled)>,
    /// The band each claimed job ranked in as it started.
    pub bands: HashMap<Build, Band>,
}

impl Agents {
    /// The CI jobs in use: those this machine's runner starts or runs, and
    /// the `held` ones its pooled claims hold room for.
    pub async fn job_activities(&self, daemon: &dyn Daemon, held: &[HeldJob]) -> Result<JobsInUse> {
        let mut jobs = JobsInUse::default();
        for job in daemon.jobs().job_activities().await? {
            if let (Some(space), Some(band)) = (&job.space, job.band) {
                jobs.bands.insert(Build::Job(space.clone()), band);
            }
            let controlled = self.controlled_job(&job);
            let (activity, _) = counted(job.activity, controlled.as_ref());
            jobs.activities.push(activity);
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
        let counting = self.agent_queue.counting();
        type Counted = (Option<u64>, Option<CountedAt>);
        let counted: HashMap<SpaceId, Counted> = (daemon.jobs().job_activities().await?)
            .into_iter()
            .filter_map(|job| {
                let controlled = self.controlled_job(&job);
                let (Activity::Job { cost, .. }, at) = counted(job.activity, controlled.as_ref())
                else {
                    return None;
                };
                Some((job.space?, (cost.memory(), at)))
            })
            .collect();
        let mut running = daemon.jobs().running_builds().await?;
        for build in &mut running {
            if let Some((memory, at)) = counted.get(&build.space_id) {
                let holds = build.reservation.holds.0;
                build.reservation.reserves = ByteCount(counting.reserves(*memory, holds));
                if let Some(at) = at {
                    build.reservation.counted_at = *at;
                }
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
/// a restart may run many jobs, as its earlier grant let it. Also returns
/// the [`CountedAt`] where it differs from the runner's own count at the
/// estimate, else `None`.
fn counted(activity: Activity, controlled: Option<&Controlled>) -> (Activity, Option<CountedAt>) {
    let Activity::Job {
        age,
        cost,
        memory,
        outlasting,
    } = activity
    else {
        return (activity, None);
    };
    let starting = age.is_zero();
    let (cost, jobs) = match (controlled, PerJob::of_job(&cost, cores())) {
        (Some(controlled), _) => {
            let counted = (controlled.expected(), controlled.margin());
            let cost = counted_by(cost, &controlled.per_job, counted);
            (cost, controlled.jobs())
        }
        (None, Some(per_job)) if starting => (at_one_job(cost, &per_job), 1),
        (None, _) => {
            let at = cost.memory().is_none().then_some(CountedAt::AgentStart);
            return (activity, at);
        }
    };
    let activity = Activity::Job {
        age,
        cost,
        memory,
        outlasting,
    };
    (activity, Some(CountedAt::Jobs { jobs }))
}

/// What admission counts a waiting CI job at: one job where it will run
/// under a jobserver, since it grows from there, else its whole estimate.
pub fn waiting_job_cost(cost: JobCost) -> JobCost {
    match PerJob::of_job(&cost, cores()) {
        Some(per_job) => at_one_job(cost, &per_job),
        None => cost,
    }
}

/// `cost` counted at one job of `per_job`.
fn at_one_job(cost: JobCost, per_job: &PerJob) -> JobCost {
    counted_by(
        cost,
        per_job,
        (per_job.expected(1, 0, 0), per_job.margin(1)),
    )
}

/// `cost` counted at `memory` bytes, `margin` of them for how far its
/// predictions miss, as `per_job` counts it: whose errors set the margin
/// is its model's where it has one.
fn counted_by(cost: JobCost, per_job: &PerJob, (memory, margin): (u64, u64)) -> JobCost {
    let estimate = (cost.estimate).map(|estimate| {
        let errors = (per_job.model).map(|model| model.errors);
        let margin = (estimate.margin).map(|kept| shoal_protocol::runs::Margin {
            memory: margin,
            errors: errors.unwrap_or(kept.errors),
        });
        shoal_protocol::runs::Estimate {
            memory,
            margin,
            ..estimate
        }
    });
    JobCost { estimate, ..cost }
}

#[cfg(test)]
mod tests;
