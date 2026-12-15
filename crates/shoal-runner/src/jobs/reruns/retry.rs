use std::time::Duration;

use anyhow::Result;
use shoal_daemon_base::{
    alerts::{About, NewAlert},
    claims::{ClaimKind, Wanted},
};
use shoal_forge::ci::stopped::{JobRerun, StoppedJobRequests};
use shoal_forge_types::{items::reference::ItemRef, numbers::JobId};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    alerts::AlertKind,
    hub::reruns::{CutOffJob, CutOffRerun},
    time::UnixTime,
};

use super::records::{self, StoppedJob};
use crate::{Runner, daemon::Daemon, log};

const PATIENCE: Duration = Duration::from_secs(24 * 60 * 60);

impl StoppedJob {
    /// This job as the hub reruns it in this machine's place, none for one
    /// load protection stopped, which this machine reruns.
    fn cut_off(&self) -> Option<CutOffJob> {
        Some(CutOffJob {
            run: self.run.clone(),
            job: self.id,
            name: self.name.clone(),
            cut_off_by: self.cut_off_by.clone()?,
            stopped_at: self.stopped_at,
        })
    }
}

impl Runner {
    /// Hand the hub the jobs a sleep or shutdown cut off, to rerun while this
    /// machine is away. Forget each one the hub keeps, so this machine never
    /// reruns it again.
    pub(super) async fn hand_over_cut_off_jobs(&self, daemon: &dyn Daemon) -> Result<()> {
        let _rerunning = self.claims.take(Wanted::sole(ClaimKind::JobReruns)).await?;
        let stopped = self.stopped_jobs().await?;
        let cut_off: Vec<_> = (stopped.into_iter())
            .filter_map(|job| Some((job.cut_off()?, job)))
            .collect();
        let handed = cut_off.iter().map(|(handed, _)| handed.clone()).collect();
        if !daemon.hub().hand_cut_off_jobs(handed).await? {
            return Ok(());
        }
        for (_, job) in &cut_off {
            (self.forget_job_rerun(&job.run, job.id, &job.repository_id)).await?;
        }
        Ok(())
    }

    /// Rerun the jobs Shoal ended whose runs have finished, reading their
    /// runs as often as a running job's.
    pub async fn rerun_stopped_jobs(&self) -> Result<()> {
        if !self.jobs.take_reruns_read() {
            return Ok(());
        }
        self.rerun_recorded_jobs().await
    }

    /// Rerun each recorded job whose run has finished, and tell the user of
    /// those a sleep or shutdown cut off. One caller runs at a time, so no job
    /// reruns twice.
    pub(super) async fn rerun_recorded_jobs(&self) -> Result<()> {
        let _rerunning = self.claims.take(Wanted::sole(ClaimKind::JobReruns)).await?;
        let mut reran = Vec::new();
        for job in self.stopped_jobs().await? {
            let rerun = self.rerun(&job).await;
            if let (Ok(JobRerun::Rerun), Some(cause)) = (&rerun, &job.cut_off_by) {
                reran.push(format!("{} of {}, cut off by {cause}", job.name, job.run));
            }
            if self.rerun_settled(&job, rerun).await {
                (self.forget_job_rerun(&job.run, job.id, &job.repository_id)).await?;
            }
        }
        self.notify_reruns(&reran).await;
        Ok(())
    }

    async fn stopped_jobs(&self) -> Result<Vec<StoppedJob>> {
        Ok(records::stopped(&self.store.state()))
    }

    /// Have the forge rerun `job` as the user.
    async fn rerun(&self, job: &StoppedJob) -> Result<JobRerun> {
        let forge = self.forges.item_forge(&job.run).await?;
        (forge.rerun_job(&self.forges.user_account(), &job.run, job.id)).await
    }

    /// Rerun `job`, which another machine cut off and handed the hub, on its
    /// forge as the user once its run has finished. Says so instead when this
    /// machine has no login of the user's for the forge.
    pub async fn rerun_cut_off(&self, job: &CutOffJob) -> Result<CutOffRerun> {
        let forge = self.forges.item_forge(&job.run).await?;
        let account = self.forges.user_account();
        if !account.has_login(&forge) {
            return Ok(CutOffRerun::NoLogin);
        }
        Ok(match forge.rerun_job(&account, &job.run, job.job).await? {
            JobRerun::Rerun => CutOffRerun::Rerun,
            JobRerun::Unfinished => CutOffRerun::Unfinished,
            JobRerun::Settled => CutOffRerun::Settled,
        })
    }

    /// Whether `job` is done waiting, given what its `rerun` found: rerun,
    /// needing none, or past [`PATIENCE`], which tells the user.
    async fn rerun_settled(&self, job: &StoppedJob, rerun: Result<JobRerun>) -> bool {
        let (name, run) = (&job.name, &job.run);
        let expired = UnixTime::now().duration_since(job.stopped_at) >= PATIENCE;
        let failure = match rerun {
            Ok(JobRerun::Rerun) => {
                log!("runner: reran {name} of run {run}, which Shoal stopped");
                return true;
            }
            Ok(JobRerun::Settled) => return true,
            Ok(JobRerun::Unfinished) if !expired => return false,
            Ok(JobRerun::Unfinished) => "its run has not finished".to_owned(),
            Err(error) if !expired => {
                log!("runner: rerun of {name} of run {run}: {error:#}");
                return false;
            }
            Err(error) => format!("{error:#}"),
        };
        let message = format!(
            "CI job {name}, which Shoal stopped, was not rerun: {failure}; rerun {run} on its forge"
        );
        self.alert_runner_failed(message).await;
        true
    }

    async fn forget_job_rerun(
        &self,
        run: &ItemRef,
        id: JobId,
        repository: &RepositoryId,
    ) -> Result<()> {
        let (run, repository) = (run.clone(), repository.clone());
        self.store
            .write(move |tx| records::forget(tx, &run, id, &repository))
            .await
    }

    /// Tell the user of the jobs a sleep or shutdown cut off that `reran`
    /// names, if any.
    async fn notify_reruns(&self, reran: &[String]) {
        if reran.is_empty() {
            return;
        }
        let message = format!(
            "Reran CI jobs on their forges, where any runner can take them: {}",
            reran.join("; ")
        );
        let alert = NewAlert::shoal(AlertKind::JobsRerun, About::default(), message);
        self.notifications.notify_user(alert).await;
    }
}

#[cfg(test)]
mod tests;
