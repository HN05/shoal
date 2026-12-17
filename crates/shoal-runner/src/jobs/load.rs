//! What the runner's jobs load the machine with, as admission counts it. A
//! job whose runner ended adds nothing, however long its workspace remains.
use std::time::Duration;

use anyhow::Result;
use shoal_curves::{Curve, Matcher, Prediction};
use shoal_daemon_base::run_usage::{RunKey, earlier_curves, earlier_shortfalls};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    byte_counts::ByteCount,
    model::{QueuedJob, Reservation, RunningBuild},
    rank::Band,
    state::QueueKind,
};

use crate::{Runner, daemon::Daemon, time::UnixTime};
use shoal_daemon_base::jobs::JobCost;

/// A job starting or running, as admission counts it.
#[derive(Debug, Clone, PartialEq)]
pub struct JobLoad {
    /// The workspace it runs in, once claimed.
    pub space: Option<SpaceId>,
    /// How long ago its runner started; zero for one still starting, so it holds
    /// back the next start until it runs.
    pub age: Duration,
    /// What its runs are expected to use, or a running job is predicted
    /// to need from now on.
    pub cost: JobCost,
    /// What a running job is predicted to need, where its curve so far
    /// matches its key's earlier runs.
    pub prediction: Option<Prediction>,
    /// What its workspace holds now, as its peaks count it.
    pub memory: Option<u64>,
    /// What of that its end frees no RAM of: what its workspace holds in
    /// swap and its active page cache; none where no slice reads it.
    pub outlasting: Option<u64>,
    /// The band it ranked in as admission let it start, once claimed.
    pub band: Option<Band>,
}

/// A job starting or running, as the records hold it.
struct ActiveJob {
    repository_id: RepositoryId,
    /// The workspace it runs in, once claimed.
    workspace_id: Option<SpaceId>,
    /// When its runner's execution started.
    launched_at: Option<UnixTime>,
    job: QueuedJob,
    /// Its claim's entry and its curve so far, once claimed.
    claimed: Option<(QueueEntryId, Curve)>,
    /// The band its claim keeps.
    band: Option<Band>,
}

impl Runner {
    pub async fn job_loads(&self, daemon: &dyn Daemon) -> Result<Vec<JobLoad>> {
        let loaded = self.loaded_jobs(daemon).await?;
        Ok(loaded.into_iter().map(|(_, load)| load).collect())
    }

    /// The running jobs, with what each holds and what admission reserves
    /// for it beyond that.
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
                space: job.workspace_id.clone(),
                age: now.duration_since(job.launched_at.unwrap_or(now)),
                cost: cost.predicted(prediction),
                prediction,
                memory: (job.workspace_id.as_ref()).and_then(|id| workspace_memory(daemon, id)),
                outlasting: (job.workspace_id.as_ref())
                    .and_then(|id| workspace_outlasting(daemon, id)),
                band: job.band,
            };
            loads.push((job, load));
        }
        Ok(loads)
    }

    /// The jobs admitted and not yet claimed, and the claimed jobs whose
    /// runner's execution is recorded, running or awaiting reattachment, or
    /// is still to start: under a claim that runs, or, after a restart cut
    /// one short, once its workspace runs an execution the next pass adopts.
    async fn starting_or_running_jobs(&self) -> Result<Vec<ActiveJob>> {
        let state = self.store.state();
        let admitted = self.records.queue().admitted_jobs(&state);
        let executions = self.records.executions().recorded_executions(&state);
        let claimed: Vec<_> = (super::claimed::records::claims(&state).into_iter())
            .map(|claim| {
                let claiming = super::claiming(&state, &claim.job.id);
                (claim.job, (claim.curve.curve(), claim.band), claiming)
            })
            .collect();
        let claimed_ids: std::collections::HashSet<_> =
            claimed.iter().map(|(job, ..)| job.id.clone()).collect();
        let starting = (admitted.into_iter())
            .filter(|(id, _, _)| !claimed_ids.contains(id))
            .map(|(_, repository_id, job)| ActiveJob {
                repository_id,
                workspace_id: None,
                launched_at: None,
                job,
                claimed: None,
                band: None,
            });
        let running = (claimed.into_iter())
            .filter(|(job, _, claiming)| {
                job.has_runner(&executions) || (job.execution_id.is_none() && *claiming)
            })
            .map(|(job, (curve, band), _)| ActiveJob {
                repository_id: job.repository_id,
                workspace_id: Some(job.workspace_id),
                launched_at: job.launched_at,
                job: job.job,
                claimed: Some((job.id, curve)),
                band,
            });
        Ok(starting.chain(running).collect())
    }

    /// What the claimed `job` is predicted to need from now on, matching
    /// its curve against its key's earlier runs, whose curves and
    /// shortfalls the first match reads.
    fn prediction(&self, job: &ActiveJob) -> Option<Prediction> {
        let (id, curve) = job.claimed.as_ref()?;
        let mut forecasts = self.jobs.forecasts.lock().unwrap();
        let matcher = forecasts.entry(id.clone()).or_insert_with(|| {
            let (state, key) = (self.store.state(), RunKey::ci_job(&job.job));
            Matcher::new(
                &earlier_curves(&state, &job.repository_id, &key),
                earlier_shortfalls(&state, &job.repository_id, &key),
            )
        });
        let matcher = matcher.as_mut()?;
        matcher.follow(curve);
        matcher.prediction()
    }

    /// How far the claimed job `id` used more than its prediction said,
    /// to the end of its final `curve`, none where nothing predicted it.
    pub(super) fn shortfall(&self, id: &QueueEntryId, curve: &Curve) -> Option<u64> {
        let mut forecasts = self.jobs.forecasts.lock().unwrap();
        let matcher = forecasts.get_mut(id)?.as_mut()?;
        matcher.end(curve, Duration::ZERO);
        matcher.shortfall()
    }

    /// Forget the matching of the jobs whose run is kept, or whose claim
    /// ended without one.
    fn keep_forecasts(&self, state: &shoal_store::State) {
        let unkept: std::collections::HashSet<QueueEntryId> =
            (super::claimed::records::claims(state).into_iter())
                .filter(|claim| !claim.usage_recorded)
                .map(|claim| claim.job.id)
                .collect();
        (self.jobs.forecasts.lock().unwrap()).retain(|id, _| unkept.contains(id));
    }
}

/// The claimed `job`, whose `load` says what it holds and what admission
/// counts it at; none for a job still starting.
fn running_build(
    state: &shoal_store::State,
    job: ActiveJob,
    load: JobLoad,
) -> Option<RunningBuild> {
    job.claimed.as_ref()?;
    let space_id = job.workspace_id?;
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
        reservation,
        elsewhere: false,
        repository: None,
    })
}

/// What the job's workspace `id` holds now, as its peaks count it.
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

/// The working set of the scopes the job's work runs in, with what its
/// containers hold, since they run in the runtime's own; or the latest
/// usage sample of the workspace, `sampled`, where it runs in none.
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

/// What of what the workspace `id` holds its end frees no RAM of, none
/// where no slice reads it.
fn workspace_outlasting(daemon: &dyn Daemon, id: &SpaceId) -> Option<u64> {
    let scopes = shoal_core::process::work_slice::space_outlasting(id);
    let containers = daemon.usage().workspace_containers(id);
    outlasting(
        scopes.ok().flatten(),
        containers.map(|containers| containers.outlasting_bytes),
    )
}

/// What of its scopes' working set their end frees no RAM of, with what of
/// its containers' memory their removal frees none of: what they swapped
/// out and their active page cache.
fn outlasting(scopes: Option<u64>, containers: Option<u64>) -> Option<u64> {
    scopes.map(|scopes| scopes.saturating_add(containers.unwrap_or_default()))
}

#[cfg(test)]
mod tests;
