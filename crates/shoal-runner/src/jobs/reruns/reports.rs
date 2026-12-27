//! Who hears of a job Shoal cut off: this machine's owner and agents as it
//! stops, and the spaces that follow its run, PR or branch as it runs again.
use anyhow::Result;
use shoal_core::process::machine::hostname;
use shoal_daemon_base::{
    alerts::{About, AlertKind, NewAlert},
    jobs::JobStop,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::reruns::{JobSource, RerunJob};

use super::{TELL_LIMIT, TakenJob, records::StoppedJob};
use crate::{
    Runner,
    daemon::Daemon,
    jobs::{ClaimedJob, linked, pooled::repository_of},
    log,
};

/// What cut off a job that load protection stopped.
const LOAD: &str = "load protection";

impl StoppedJob {
    pub(super) fn reran(&self) -> RerunJob {
        RerunJob {
            run: self.run.clone(),
            name: self.name.clone(),
            source: self.source.clone(),
            cut_off_by: self.cut_off_by.clone().unwrap_or_else(|| LOAD.to_owned()),
            machine: hostname(),
        }
    }
}

impl Runner {
    pub(super) async fn tell_cut_off(
        &self,
        daemon: &dyn Daemon,
        taken: &TakenJob,
        cause: &JobStop,
    ) {
        let (name, run, machine) = (&taken.job.name, &taken.run, hostname());
        let message = format!(
            "Shoal stopped CI job {name} of {run} on {machine} for {cause}. It runs again, on any runner that takes it, once its forge lets Shoal rerun it, at the latest when its run ends."
        );
        let news = NewAlert::shoal(AlertKind::JobCutOff, About::default(), message);
        (self.notifications)
            .notify(daemon.coordinators(), news)
            .await;
    }

    /// None where `job`'s runner took a job of another run than the claimed
    /// one's, which may be for anything.
    pub(super) async fn source_of(
        &self,
        daemon: &dyn Daemon,
        job: &ClaimedJob,
        taken: &TakenJob,
    ) -> Option<JobSource> {
        if taken.job.run != job.job.job.run {
            return None;
        }
        let repositories = daemon.repositories().repositories().await;
        let repositories = repositories
            .inspect_err(|error| {
                log!(
                    "runner: {} runs for unknown spaces: {error:#}",
                    taken.job.name
                )
            })
            .ok()?;
        let repository = (repositories.iter()).find(|repo| repo.id == job.repository_id)?;
        Some(JobSource {
            origin: repository.origin_key()?,
            trigger: job.job.run.trigger.clone(),
        })
    }

    /// Tell the spaces that follow `job`, on any machine, that it runs again.
    /// The hub has [`TELL_LIMIT`] to answer.
    pub(super) async fn tell_reran(&self, daemon: &dyn Daemon, job: &RerunJob) {
        if let Err(error) = self.report_rerun(daemon, job).await {
            log!("runner: the spaces here did not hear that {job} runs again: {error:#}");
        }
        let told = tokio::time::timeout(TELL_LIMIT, daemon.hub().tell_rerun(job))
            .await
            .unwrap_or_else(|_| Err(anyhow::anyhow!("the hub did not answer in time")));
        if let Err(error) = told {
            log!("runner: other machines did not hear that {job} runs again: {error:#}");
        }
    }

    /// Report `job` to the spaces here that follow it.
    pub async fn report_rerun(&self, daemon: &dyn Daemon, job: &RerunJob) -> Result<()> {
        let message = format!("Shoal reran {job}. No fix is needed for that stop.");
        for (space, by) in self.following_rerun(daemon, job).await? {
            daemon
                .links()
                .queue_rerun(&space, by, message.clone())
                .await?;
        }
        Ok(())
    }

    async fn following_rerun(
        &self,
        daemon: &dyn Daemon,
        job: &RerunJob,
    ) -> Result<Vec<(SpaceId, String)>> {
        let spaces = daemon.spaces().present_spaces().await?;
        let Some(source) = &job.source else {
            return Ok(linked::linking(&spaces, &job.run));
        };
        let Some(repository) = repository_of(daemon, &source.origin).await? else {
            return Ok(linked::linking(&spaces, &job.run));
        };
        let run = (&job.run, &source.trigger);
        Ok(linked::following(
            &spaces,
            job.run.repository(),
            &repository.id,
            run,
        ))
    }
}

#[cfg(test)]
mod tests;
