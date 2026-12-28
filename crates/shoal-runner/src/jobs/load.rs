//! A job whose runner ended adds nothing, however long its workspace remains.
use std::time::Duration;

use anyhow::Result;
use shoal_curves::{Curve, Prediction, Recording};
use shoal_daemon_base::run_usage::{Asked, RunKey, forecast};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    byte_counts::ByteCount,
    model::{QueuedJob, Reservation, RunningBuild},
    rank::Band,
    state::QueueKind,
};

use crate::{Runner, daemon::Daemon, time::UnixTime};
use shoal_daemon_base::jobs::JobCost;

#[derive(Debug, Clone, PartialEq)]
pub struct JobLoad {
    pub space: Option<SpaceId>,
    /// Zero for a job still starting, so it holds back the next start until it
    /// runs.
    pub age: Duration,
    pub cost: JobCost,
    pub prediction: Option<Prediction>,
    pub memory: Option<u64>,
    /// What of `memory` its end frees no RAM of: swap and active page cache.
    /// None where no slice reads it.
    pub outlasting: Option<u64>,
    pub band: Option<Band>,
}

struct ActiveJob {
    has_process: bool,
    repository_id: RepositoryId,
    space_id: Option<SpaceId>,
    launched_at: Option<UnixTime>,
    job: QueuedJob,
    claimed: Option<(QueueEntryId, Recording)>,
    band: Option<Band>,
}

impl Runner {
    pub async fn job_loads(&self, daemon: &dyn Daemon) -> Result<Vec<JobLoad>> {
        let loaded = self.loaded_jobs(daemon).await?;
        Ok(loaded.into_iter().map(|(_, load)| load).collect())
    }

    pub async fn running_builds(&self, daemon: &dyn Daemon) -> Result<Vec<RunningBuild>> {
        let loaded = self.loaded_jobs(daemon).await?;
        let state = self.store.state();
        Ok((loaded.into_iter())
            .filter_map(|(job, load)| running_build(&state, job, load))
            .collect())
    }

    async fn loaded_jobs(&self, daemon: &dyn Daemon) -> Result<Vec<(ActiveJob, JobLoad)>> {
        let now = UnixTime::now();
        let jobs = self.starting_or_running_jobs().await?;
        self.keep_forecasts(&self.store.state());
        let mut loads = Vec::new();
        for job in jobs {
            let prediction = self.prediction(&job);
            let cost = self.job_cost(&job.repository_id, &job.job).await?;
            let load = JobLoad {
                space: job.space_id.clone(),
                age: now.duration_since(job.launched_at.unwrap_or(now)),
                cost: cost.predicted(prediction),
                prediction,
                memory: (job.space_id.as_ref()).and_then(|id| workspace_memory(daemon, id)),
                outlasting: (job.space_id.as_ref()).and_then(|id| workspace_outlasting(daemon, id)),
                band: job.band,
            };
            loads.push((job, load));
        }
        Ok(loads)
    }

    /// A claimed job counts while its runner's execution is recorded or is
    /// still to start: under a claim that runs, or, after a restart cut one
    /// short, once its workspace runs an execution the next pass adopts.
    async fn starting_or_running_jobs(&self) -> Result<Vec<ActiveJob>> {
        let state = self.store.state();
        let admitted = self.records.queue().admitted_jobs(&state);
        let executions = self.records.executions().recorded_executions(&state);
        let claimed: Vec<_> = (super::claimed::records::claims(&state).into_iter())
            .map(|claim| {
                let claiming = super::claiming(&state, &claim.job.id);
                (claim.job, (claim.curve, claim.band), claiming)
            })
            .collect();
        let claimed_ids: std::collections::HashSet<_> =
            claimed.iter().map(|(job, ..)| job.id.clone()).collect();
        let starting = (admitted.into_iter())
            .filter(|(id, _, _)| !claimed_ids.contains(id))
            .map(|(_, repository_id, job)| ActiveJob {
                has_process: false,
                repository_id,
                space_id: None,
                launched_at: None,
                job,
                claimed: None,
                band: None,
            });
        let running = (claimed.into_iter()).filter_map(|(job, (curve, band), claiming)| {
            let has_process = job.has_runner(&executions);
            if !has_process && (job.execution_id.is_some() || !claiming) {
                return None;
            }
            Some(ActiveJob {
                has_process,
                repository_id: job.repository_id,
                space_id: Some(job.space_id),
                launched_at: job.launched_at,
                job: job.job,
                claimed: Some((job.id, curve)),
                band,
            })
        });
        Ok(starting.chain(running).collect())
    }

    fn prediction(&self, job: &ActiveJob) -> Option<Prediction> {
        let (id, curve) = job.claimed.as_ref()?;
        let mut forecasts = self.jobs.forecasts.lock().unwrap();
        let forecast = forecasts.entry(id.clone()).or_insert_with(|| {
            let (state, key) = (self.store.state(), RunKey::ci_job(&job.job));
            forecast(&state, &job.repository_id, Asked::by_key(&key))
        });
        forecast.follow(curve.clone());
        forecast.prediction()
    }

    pub(super) fn shortfall(&self, id: &QueueEntryId, curve: &Curve) -> Option<u64> {
        let mut forecasts = self.jobs.forecasts.lock().unwrap();
        let forecast = forecasts.get_mut(id)?;
        // The curve is the one the forecast followed, from its start.
        forecast.end_from_start(curve);
        forecast.shortfall()
    }

    fn keep_forecasts(&self, state: &shoal_store::State) {
        let unkept: std::collections::HashSet<QueueEntryId> =
            (super::claimed::records::claims(state).into_iter())
                .filter(|claim| !claim.usage_recorded)
                .map(|claim| claim.job.id)
                .collect();
        (self.jobs.forecasts.lock().unwrap()).retain(|id, _| unkept.contains(id));
    }
}

fn running_build(
    state: &shoal_store::State,
    job: ActiveJob,
    load: JobLoad,
) -> Option<RunningBuild> {
    job.claimed.as_ref()?;
    let space_id = job.space_id?;
    let name = shoal_store::space_records::name_of(state, &space_id)?;
    let holds = load.memory.unwrap_or(0);
    let reservation = Reservation {
        holds: ByteCount(holds),
        reserves: ByteCount(load.cost.memory().unwrap_or(0).saturating_sub(holds)),
        predicted_from: (load.prediction)
            .map(|prediction| u32::try_from(prediction.neighbours).unwrap_or(u32::MAX)),
    };
    Some(RunningBuild {
        kind: QueueKind::Job,
        repository_id: job.repository_id,
        space_id,
        name,
        runs: Some(job.job.job.name.clone()),
        has_process: job.has_process,
        reservation,
        elsewhere: false,
        repository: None,
    })
}

fn workspace_memory(daemon: &dyn Daemon, id: &SpaceId) -> Option<u64> {
    let usage = daemon.usage();
    let working_set = shoal_core::process::work_slice::space_working_set(id);
    held_memory(
        working_set.ok().flatten(),
        usage.workspace_usage(id).map(|usage| usage.memory_bytes),
        usage
            .workspace_containers(id)
            .map(|containers| containers.memory_bytes),
    )
}

/// Adds the containers' memory, since they run in the runtime's own scopes.
fn held_memory(
    working_set: Option<u64>,
    sampled: Option<u64>,
    containers: Option<u64>,
) -> Option<u64> {
    match working_set {
        Some(working_set) => Some(working_set.saturating_add(containers.unwrap_or_default())),
        None => sampled,
    }
}

fn workspace_outlasting(daemon: &dyn Daemon, id: &SpaceId) -> Option<u64> {
    let scopes = shoal_core::process::work_slice::space_outlasting(id);
    let containers = daemon.usage().workspace_containers(id);
    outlasting(
        scopes.ok().flatten(),
        containers.map(|containers| containers.outlasting_bytes),
    )
}

fn outlasting(scopes: Option<u64>, containers: Option<u64>) -> Option<u64> {
    scopes.map(|scopes| scopes.saturating_add(containers.unwrap_or_default()))
}

#[cfg(test)]
mod tests;
