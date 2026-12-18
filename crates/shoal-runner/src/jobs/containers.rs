//! The containers of CI jobs the runner runs in containers. A job's record
//! names the API it starts them on before they start, what the runtime
//! creates for it before the runtime creates it, and what their removal
//! deletes before it deletes anything, so a removal cut short finishes on
//! a later pass, also after the job's claim and workspace went. A job's
//! records and removals run one at a time under a stored claim, each from
//! the record as it stands then, so none forgets what another recorded.
use std::collections::{BTreeSet, HashSet};

use anyhow::{Context, Result};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_daemon_base::containers::{JobContainerHosts, JobContainerRemoval};
use shoal_ids::space_ids::SpaceId;

use super::ClaimedJob;
use crate::{Runner, daemon::Daemon, log};

pub(crate) mod records;

use records::ContainerJob;

impl Runner {
    /// Record that the job in `space` runs its containers on the API at
    /// `docker_host`, before it starts them.
    pub(super) async fn record_container_job(
        &self,
        space: &SpaceId,
        docker_host: &str,
    ) -> Result<()> {
        let job = ContainerJob {
            space: space.clone(),
            docker_host: docker_host.to_owned(),
            removal: None,
        };
        self.put_container_job(job).await
    }

    /// Add `created`, which the runtime of the job in `space` is about to
    /// create, to what removing the job's containers deletes. Only a job
    /// recorded as running in containers creates anything.
    pub async fn record_created_job_containers(
        &self,
        space: &SpaceId,
        created: JobContainerRemoval,
    ) -> Result<()> {
        let _recording = self.claim_removal(space).await?;
        let recorded = records::get(&self.store.state(), space)
            .with_context(|| format!("no CI job in {space} runs in containers"))?;
        self.put_container_job(recorded.removing(created)).await
    }

    /// Remove the containers of `job`, whose runner a stop just ended, with
    /// their volumes and networks, logging a failure. Its record stays for
    /// its end, which tries again.
    pub(super) async fn remove_stopped_job_containers(
        &self,
        daemon: &dyn Daemon,
        job: &ClaimedJob,
    ) {
        if let Err(error) = self.remove_job_containers(daemon, job).await {
            log!("runner: the containers of {}: {error:#}", job.job.job.name);
        }
    }

    async fn remove_job_containers(&self, daemon: &dyn Daemon, job: &ClaimedJob) -> Result<()> {
        let _removing = self.claim_removal(&job.space_id).await?;
        let Some(recorded) = records::get(&self.store.state(), &job.space_id) else {
            return Ok(());
        };
        self.remove_containers(daemon, &recorded).await?;
        let removed = ContainerJob {
            removal: None,
            ..recorded
        };
        self.put_container_job(removed).await
    }

    /// Remove the containers of the ended `job`, and forget it once they
    /// are gone.
    pub(super) async fn finish_job_containers(
        &self,
        daemon: &dyn Daemon,
        job: &ClaimedJob,
    ) -> Result<()> {
        let _removing = self.claim_removal(&job.space_id).await?;
        let Some(recorded) = records::get(&self.store.state(), &job.space_id) else {
            return Ok(());
        };
        self.finish_containers(daemon, &recorded).await
    }

    /// Record what the containers of each running container job hold, as
    /// their removal would delete it, logging each failure. forgejo-runner
    /// deletes a job's containers before their volumes and networks, so a
    /// runner killed between the two leaves only the record naming them.
    /// A pass records a job's containers once it has run as long as a pass.
    pub(super) async fn record_running_job_containers(&self, daemon: &dyn Daemon) {
        let state = self.store.state();
        let claimed: HashSet<SpaceId> = super::claimed::records::spaces(&state).cloned().collect();
        let running = (records::all(&state).into_iter()).filter(|job| claimed.contains(&job.space));
        for job in running {
            if let Err(error) = self.record_job_containers(daemon, &job.space).await {
                log!(
                    "runner: the containers of the CI job in {}: {error:#}",
                    job.space
                );
            }
        }
    }

    /// Record what the containers of `job` hold before a stop signals its
    /// runner, logging a failure: the signal sets off forgejo-runner's own
    /// cleanup, which a stop may cut short between the containers and
    /// their volumes.
    pub(super) async fn record_stopping_job_containers(
        &self,
        daemon: &dyn Daemon,
        job: &ClaimedJob,
    ) {
        if let Err(error) = self.record_job_containers(daemon, &job.space_id).await {
            log!("runner: the containers of {}: {error:#}", job.job.job.name);
        }
    }

    /// Add what the runtime lists of the containers of the job in `space`
    /// to what its record names, under the claim its removals take.
    async fn record_job_containers(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        let _recording = self.claim_removal(space).await?;
        let Some(recorded) = records::get(&self.store.state(), space) else {
            return Ok(());
        };
        let containers = daemon.job_containers();
        let listed = (containers.job_container_removal(&recorded.docker_host, space)).await?;
        let named = recorded.clone().removing(listed);
        if named == recorded {
            return Ok(());
        }
        self.put_container_job(named).await
    }

    /// Remove the containers of every job no claim holds, logging each
    /// failure, which the next pass retries: those a recorded removal left,
    /// and those a runtime lists for a job no record names.
    pub(super) async fn sweep_job_containers(&self, daemon: &dyn Daemon) {
        for job in self.unclaimed_container_jobs(daemon).await {
            log!(
                "runner: removing the containers the ended CI job in {} left",
                job.space
            );
            if let Err(error) = self.finish_unclaimed(daemon, job.clone()).await {
                log!(
                    "runner: the containers of the ended CI job in {}: {error:#}",
                    job.space
                );
            }
        }
    }

    /// The container jobs no claim holds.
    async fn unclaimed_container_jobs(&self, daemon: &dyn Daemon) -> Vec<ContainerJob> {
        // List before reading the claims and records: a job's claim and
        // record come before its containers start, so a job listed here
        // that neither holds after has ended.
        let listed = daemon.job_containers().job_container_spaces().await;
        let state = self.store.state();
        let claimed = super::claimed::records::spaces(&state).cloned().collect();
        unclaimed(records::all(&state), listed, &claimed)
    }

    /// Finish the removal of `job`'s containers, from its record as it
    /// stands once no other removal of them runs.
    async fn finish_unclaimed(&self, daemon: &dyn Daemon, job: ContainerJob) -> Result<()> {
        let _removing = self.claim_removal(&job.space).await?;
        let job = records::get(&self.store.state(), &job.space).unwrap_or(job);
        self.finish_containers(daemon, &job).await
    }

    /// Wait until no other removal of the containers of the job in `space`
    /// runs, and keep them from starting until the claim drops.
    async fn claim_removal(&self, space: &SpaceId) -> Result<Claim> {
        let wanted = Wanted::exclusive(ClaimKind::JobContainers, [space]);
        self.claims.take(wanted).await
    }

    async fn finish_containers(&self, daemon: &dyn Daemon, job: &ContainerJob) -> Result<()> {
        self.remove_containers(daemon, job).await?;
        let space = job.space.clone();
        self.store
            .write(move |tx| records::forget(tx, &space))
            .await
    }

    async fn put_container_job(&self, job: ContainerJob) -> Result<()> {
        self.store.write(move |tx| records::put(tx, &job)).await
    }

    /// The APIs recorded jobs started containers on, those of running
    /// jobs apart.
    pub fn container_job_hosts(&self) -> JobContainerHosts {
        let state = self.store.state();
        let claimed = super::claimed::records::spaces(&state).cloned().collect();
        container_hosts(records::all(&state), &claimed)
    }

    /// Remove what the runtime of `job` lists of its containers, and what a
    /// removal cut short left, recording that before deleting any of it.
    async fn remove_containers(&self, daemon: &dyn Daemon, job: &ContainerJob) -> Result<()> {
        let containers = daemon.job_containers();
        let listed = containers
            .job_container_removal(&job.docker_host, &job.space)
            .await?;
        let removal = listed.merged(job.removal.clone().unwrap_or_default());
        if removal.is_empty() {
            return Ok(());
        }
        let removing = ContainerJob {
            removal: Some(removal.clone()),
            ..job.clone()
        };
        self.put_container_job(removing).await?;
        containers
            .remove_job_containers(&job.docker_host, &removal)
            .await
    }
}

/// The APIs of `recorded` jobs: running those of the jobs a space of
/// `claimed` runs, ended those that only jobs no claim holds name, whose
/// removal failed and whose containers may still run.
fn container_hosts(recorded: Vec<ContainerJob>, claimed: &HashSet<SpaceId>) -> JobContainerHosts {
    let (running, ended): (Vec<_>, Vec<_>) =
        (recorded.into_iter()).partition(|job| claimed.contains(&job.space));
    let running: BTreeSet<String> = running.into_iter().map(|job| job.docker_host).collect();
    let ended = (ended.into_iter())
        .map(|job| job.docker_host)
        .filter(|host| !running.contains(host))
        .collect();
    JobContainerHosts { running, ended }
}

/// The jobs whose containers the sweep removes: those of `recorded` that no
/// space of `claimed` runs, and those of `listed` that none runs and no
/// record names, on the API that lists them.
fn unclaimed(
    recorded: Vec<ContainerJob>,
    listed: Vec<(String, SpaceId)>,
    claimed: &HashSet<SpaceId>,
) -> Vec<ContainerJob> {
    let named: HashSet<SpaceId> = recorded.iter().map(|job| job.space.clone()).collect();
    let unrecorded = (listed.into_iter())
        .filter(|(_, space)| !named.contains(space))
        .map(|(docker_host, space)| ContainerJob {
            space,
            docker_host,
            removal: None,
        });
    let mut jobs: Vec<ContainerJob> = recorded.into_iter().chain(unrecorded).collect();
    jobs.retain(|job| !claimed.contains(&job.space));
    jobs.sort_by(|a, b| a.space.cmp(&b.space));
    jobs.dedup_by(|a, b| a.space == b.space);
    jobs
}

#[cfg(test)]
mod tests;
