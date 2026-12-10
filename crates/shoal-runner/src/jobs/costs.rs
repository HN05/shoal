//! What each repository's CI jobs use, and what admission expects a run of a
//! job to use.
use std::time::Duration;

use anyhow::Result;
use shoal_curves::{Cpu, Programs, Reading};
use shoal_daemon_base::{
    jobs::{JobCost, JobStop},
    run_usage::{RunKey, RunStop, RunUsage, expected_memory, record_run},
};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::model::{QueuedJob, WorkspaceUsage};

use super::ClaimedJob;
use super::claimed::records::{self, Claim};
use crate::{Runner, daemon::Daemon, time::UnixTime};

/// The step of a job's curve, which reads the workspace usage samples
/// taken every 10 seconds.
pub(crate) const CURVE_STEP: Duration = Duration::from_secs(10);

impl Runner {
    /// Add each claimed job's workspace's latest usage sample to the job's
    /// peak memory and curve.
    pub async fn sample_job_usage(&self, daemon: &dyn Daemon) -> Result<()> {
        let now = UnixTime::now();
        for job in self.claimed_jobs().await? {
            let Some(usage) = daemon.usage().workspace_usage(&job.workspace_id) else {
                continue;
            };
            let sample = Sample {
                usage,
                programs: daemon.usage().workspace_programs(&job.workspace_id),
                at: now,
            };
            let id = job.id.clone();
            self.store
                .write(move |tx| records::amend(tx, &id, |claim| add_sample(claim, sample)))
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
        let (id, repository, key) = (
            job.id.clone(),
            job.repository_id.clone(),
            RunKey::ci_job(&job.job),
        );
        let now = UnixTime::now();
        self.store
            .write(move |tx| {
                // Before the run counts: what admission counted the job at,
                // unless another run of it ended since.
                let estimate =
                    expected_memory(&tx.state(), &repository, &key).map(|estimate| estimate.memory);
                let ended = |claim| ended_run(&claim, now, estimate);
                let Some(run) = records::get(&tx.state(), &id).and_then(ended) else {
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

    /// What a run of `job` in `repository_id` is expected to use, none
    /// while its estimate is unknown.
    pub async fn job_cost(&self, repository_id: &RepositoryId, job: &QueuedJob) -> Result<JobCost> {
        let estimate = expected_memory(&self.store.state(), repository_id, &RunKey::ci_job(job));
        Ok(JobCost { estimate })
    }
}

/// What a usage sample found in a claimed job's workspace.
struct Sample {
    usage: WorkspaceUsage,
    /// The programs its processes ran.
    programs: Programs,
    /// When it was read.
    at: UnixTime,
}

/// Raise `claim`'s peak to the memory `sample` shows, and add the sample to
/// its curve.
fn add_sample(claim: &mut Claim, sample: Sample) {
    let Sample {
        usage,
        programs,
        at,
    } = sample;
    let memory = usage.memory_bytes;
    claim.peak_memory = Some(claim.peak_memory.unwrap_or_default().max(memory));
    claim.curve.record(Reading {
        at: at.duration_since(claim.started_at),
        memory,
        cpu: (usage.cpu_percent).map(|percent| Cpu::Cores(percent / 100.0)),
        concurrency: None,
        programs,
    });
}

/// Whether a sample saw `claim` run and no run of it is kept or discarded
/// yet.
fn usage_unkept(claim: &Claim) -> bool {
    !claim.usage_recorded && claim.peak_memory.is_some()
}

/// What `claim`, which ended at `now` and was counted at `estimate`, used,
/// unless no sample saw it run or it is kept already.
fn ended_run(claim: &Claim, now: UnixTime, estimate: Option<u64>) -> Option<RunUsage> {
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
        estimate,
        // A job never pauses.
        pauses: Vec::new(),
        stop: claim.stop,
        curve: claim.curve.curve(),
    })
}

#[cfg(test)]
mod tests;
