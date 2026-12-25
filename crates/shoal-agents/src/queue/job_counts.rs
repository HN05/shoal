use std::collections::HashMap;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{byte_counts::ByteCount, model::RunningBuild, rank::Band};

use super::concurrency::{Build, Controlled, PerJob};
use super::held_jobs::HeldJob;
use super::state::JobRun;
use super::timeline;
use crate::{
    Agents,
    capacity::{Activity, JobCost, cores},
    daemon::Daemon,
};

#[derive(Debug, Clone, PartialEq)]
pub struct JobActivity {
    pub space: Option<SpaceId>,
    pub activity: Activity,
    pub band: Option<Band>,
}

#[derive(Debug, Default)]
pub struct JobsInUse {
    pub activities: Vec<Activity>,
    pub controlled: Vec<(Build, Controlled)>,
    pub bands: HashMap<Build, Band>,
}

impl Agents {
    pub async fn job_activities(&self, daemon: &dyn Daemon, held: &[HeldJob]) -> Result<JobsInUse> {
        let mut jobs = JobsInUse::default();
        for job in daemon.jobs().job_activities().await? {
            if let (Some(space), Some(band)) = (&job.space, job.band) {
                jobs.bands.insert(Build::Job(space.clone()), band);
            }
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

    pub async fn running_job_builds(&self, daemon: &dyn Daemon) -> Result<Vec<RunningBuild>> {
        let counting = self.agent_queue.counting();
        let counted: HashMap<SpaceId, Option<u64>> = (daemon.jobs().job_activities().await?)
            .into_iter()
            .filter_map(|job| {
                let controlled = self.controlled_job(&job);
                let Activity::Job { cost, .. } = counted(job.activity, controlled.as_ref()) else {
                    return None;
                };
                Some((job.space?, cost.memory()))
            })
            .collect();
        let mut running = daemon.jobs().running_builds().await?;
        for build in &mut running {
            if let Some(counted) = counted.get(&build.space_id) {
                let holds = build.reservation.holds.0;
                build.reservation.reserves = ByteCount(counting.reserves(*counted, holds));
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

/// A job the daemon has yet to hear from after a restart may run many jobs, as
/// its earlier grant let it.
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
    let cost = match (controlled, PerJob::of_job(&cost, cores())) {
        (Some(controlled), _) => {
            let counted = (controlled.expected(), controlled.margin());
            counted_by(cost, &controlled.per_job, counted)
        }
        (None, Some(per_job)) if starting => at_one_job(cost, &per_job),
        (None, _) => return activity,
    };
    Activity::Job {
        age,
        cost,
        memory,
        outlasting,
    }
}

/// It grows from one job where it will run under a jobserver.
pub fn waiting_job_cost(cost: JobCost) -> JobCost {
    match PerJob::of_job(&cost, cores()) {
        Some(per_job) => at_one_job(cost, &per_job),
        None => cost,
    }
}

fn at_one_job(cost: JobCost, per_job: &PerJob) -> JobCost {
    counted_by(
        cost,
        per_job,
        (per_job.expected(1, 0, 0), per_job.margin(1)),
    )
}

/// Whose errors set the margin is its model's where it has one.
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
