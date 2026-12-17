//! What each repository's CI jobs use, and what admission expects a run of a
//! job to use.
use std::time::Duration;

use anyhow::Result;
use shoal_core::tmp_dirs::Layout;
use shoal_curves::{Cpu, FifoUse, Reading};
use shoal_daemon_base::{
    jobs::{JobCost, JobStop},
    run_usage::{
        RunKey, RunStop, RunUsage, expected_job_jobs, expected_job_memory, job_admitted_at,
        lower_bound_after_stop, record_run,
    },
};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::{model::QueuedJob, runs::Tokens};

use super::ClaimedJob;
use super::claimed::records::{self, Claim};
use super::jobserver::{Eligibility, fifo_readable, runs_under_jobserver};
use crate::{
    Runner,
    daemon::{Daemon, WorkspaceSample},
    time::UnixTime,
};

/// The step of a job's curve, which reads the workspace usage samples
/// taken every 10 seconds.
pub(crate) const CURVE_STEP: Duration = Duration::from_secs(10);

impl Runner {
    /// Add each claimed job's workspace's latest usage sample to the job's
    /// peak memory and curve.
    pub async fn sample_job_usage(&self, daemon: &dyn Daemon) -> Result<()> {
        for job in self.claimed_jobs().await? {
            let Some(sample) = daemon.usage().workspace_sample(&job.workspace_id) else {
                continue;
            };
            let tokens = daemon.queue().job_tokens(&job.workspace_id);
            let id = job.id.clone();
            self.store
                .write(move |tx| records::amend(tx, &id, |claim| add_sample(claim, sample, tokens)))
                .await?;
        }
        Ok(())
    }

    /// Raise the peak memory of the claimed job `id` to `memory` bytes.
    pub(super) async fn raise_job_peak(&self, id: &QueueEntryId, memory: u64) -> Result<()> {
        let id = id.clone();
        self.store
            .write(move |tx| {
                records::amend(tx, &id, |claim| {
                    claim.peak_memory = Some(claim.peak_memory.unwrap_or_default().max(memory));
                })
            })
            .await
    }

    /// Record that `cause` cut the run of the claimed job `id` short, so
    /// its estimate counts it above its peak where it passed the estimate
    /// and leaves it out otherwise.
    pub(super) async fn mark_job_cut_short(&self, id: &QueueEntryId, cause: JobStop) -> Result<()> {
        let (id, stop) = (id.clone(), RunStop::of_job(cause));
        self.store
            .write(move |tx| records::amend(tx, &id, |claim| claim.stop = Some(stop)))
            .await
    }

    /// Record that the kernel's OOM killer killed a process of the claimed
    /// job `id`, so its estimate counts it above its peak.
    pub(super) async fn mark_job_oom_killed(&self, id: &QueueEntryId) -> Result<()> {
        let id = id.clone();
        self.store
            .write(move |tx| records::amend(tx, &id, |claim| claim.oom_killed = true))
            .await
    }

    /// Keep what the ended `job` used as the latest run of its job. Nothing is
    /// kept when no sample saw it run, or when a removal tried again kept it
    /// already.
    pub async fn record_job_usage(&self, job: &ClaimedJob) -> Result<()> {
        let (id, repository, queued) = (job.id.clone(), job.repository_id.clone(), job.job.clone());
        let key = RunKey::ci_job(&queued);
        let now = UnixTime::now();
        let claim = records::get(&self.store.state(), &id);
        let shortfall = claim.and_then(|claim| self.shortfall(&id, &claim.curve.curve()));
        self.store
            .write(move |tx| {
                // Before the run counts: what admission counted the job at
                // for the jobs it ran, unless another run of it ended since.
                let Some(claim) = records::get(&tx.state(), &id) else {
                    return Ok(());
                };
                let jobs = claim.curve.curve().most_jobs();
                let estimate = job_admitted_at(&tx.state(), &repository, &queued, jobs);
                let Some(run) = ended_run(
                    &claim,
                    now,
                    Counted {
                        estimate,
                        shortfall,
                    },
                ) else {
                    return Ok(());
                };
                records::amend(tx, &id, |claim| claim.usage_recorded = true)?;
                record_run(tx, &repository, &key, &run);
                Ok(())
            })
            .await
    }

    /// Whether a sample saw the claimed job `id` run and no run of it is
    /// kept or discarded yet.
    pub(super) async fn job_usage_unkept(&self, id: &QueueEntryId) -> Result<bool> {
        let claim = records::get(&self.store.state(), id);
        Ok(claim.is_some_and(|claim| usage_unkept(&claim)))
    }

    /// Keep no run of the claimed job `id` for its job's cost, as for one
    /// whose runner never took it and so used nothing a run does.
    pub(super) async fn discard_job_usage(&self, id: &QueueEntryId) -> Result<()> {
        let id = id.clone();
        self.store
            .write(move |tx| records::amend(tx, &id, |claim| claim.usage_recorded = true))
            .await
    }

    /// The bytes the claimed `job` needs at least as protection stops its
    /// run now, as its runs here, its run's peak so far, the room an idle
    /// machine let it use and the lower bound it carries tell; none where
    /// nothing says it needs more than it reached.
    pub(super) async fn lower_bound_at_stop(&self, job: &ClaimedJob) -> Result<Option<u64>> {
        let state = self.store.state();
        let claim = records::get(&state, &job.id);
        let ran = claim.and_then(|claim| {
            Some((
                claim.peak_memory?,
                claim.curve.curve().most_jobs(),
                claim.may_use,
            ))
        });
        Ok(match ran {
            Some(ran) => lower_bound_after_stop(&state, &job.repository_id, &job.job, ran),
            None => job.job.lower_bound,
        })
    }

    /// What a run of `job` in `repository_id` is expected to use, none
    /// while its estimate is unknown, with what its runs say of its jobs
    /// where it runs under a jobserver.
    pub async fn job_cost(&self, repository_id: &RepositoryId, job: &QueuedJob) -> Result<JobCost> {
        let state = self.store.state();
        let estimate = expected_job_memory(&state, repository_id, job);
        let repository = shoal_store::repositories::repository(&state, repository_id);
        let eligibility = Eligibility {
            memory_read: self.config().machine.overload.memory.enabled,
            estimate_known: estimate.is_some(),
            fifo_readable: (repository.as_ref())
                .is_some_and(|repository| fifo_readable(&Layout::of(repository))),
        };
        let controlled = runs_under_jobserver(&job.job.labels, eligibility);
        let jobs = controlled.then(|| expected_job_jobs(&state, repository_id, job));
        Ok(JobCost {
            estimate,
            jobs,
            predicted_floor: None,
        })
    }
}

/// Raise `claim`'s peak to the memory `sample`, a usage sample of its
/// workspace, shows, and add the sample to its curve with the jobs and
/// fifo use its jobserver's `tokens` show, unless the claim took it, or a
/// later one, before: the runner's passes do not wait for the next sample.
fn add_sample(claim: &mut Claim, sample: WorkspaceSample, tokens: Option<Tokens>) {
    let WorkspaceSample {
        usage,
        programs,
        sampled_at,
    } = sample;
    let at = sampled_at.duration_since(claim.started_at);
    if claim.curve.latest().is_some_and(|latest| latest >= at) {
        return;
    }
    let memory = usage.memory_bytes;
    claim.peak_memory = Some(claim.peak_memory.unwrap_or_default().max(memory));
    claim.curve.record(Reading {
        at,
        memory,
        cpu: (usage.cpu_percent).map(|percent| Cpu::Cores(percent / 100.0)),
        concurrency: tokens.map(Tokens::jobs),
        programs,
        fifo: tokens.map_or(FifoUse::Unknown, Tokens::fifo_use),
    });
}

/// Whether a sample saw `claim` run and no run of it is kept or discarded
/// yet.
fn usage_unkept(claim: &Claim) -> bool {
    !claim.usage_recorded && claim.peak_memory.is_some()
}

/// How admission counted a job's run.
#[derive(Debug, Clone, Copy, Default)]
struct Counted {
    /// The bytes admission counted the run at, or the less it may use.
    estimate: Option<u64>,
    /// The most bytes the run used beyond its prediction.
    shortfall: Option<u64>,
}

/// What `claim`, which ended at `now` and was `counted`, used, unless no
/// sample saw it run or it is kept already.
fn ended_run(claim: &Claim, now: UnixTime, counted: Counted) -> Option<RunUsage> {
    if !usage_unkept(claim) {
        return None;
    }
    let launched = claim.job.launched_at.unwrap_or(claim.started_at);
    Some(RunUsage {
        ended_at: now,
        peak_memory: claim.peak_memory?,
        duration: now.duration_since(launched),
        whole: claim.stop.is_none(),
        oom_killed: claim.oom_killed,
        estimate: (counted.estimate)
            .map(|estimate| claim.may_use.map_or(estimate, |may| estimate.min(may))),
        // A job never pauses.
        pauses: Vec::new(),
        stop: claim.stop,
        curve: claim.curve.curve(),
        after_stop: false,
        failed: false,
        shortfall: counted.shortfall,
    })
}

#[cfg(test)]
mod tests;
