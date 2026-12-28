use std::time::Duration;

use anyhow::Result;
use futures_util::future::join_all;
use shoal_daemon_base::{
    alerts::{About, NewAlert},
    claims::{ClaimKind, Wanted},
};
use shoal_forge::ci::stopped::{JobRerun, StoppedJobRequests};
use shoal_protocol::{
    alerts::AlertKind,
    hub::reruns::{CutOffJob, CutOffRerun, RerunJob},
    time::UnixTime,
};

use super::records::{self, StoppedJob};
use crate::{Runner, daemon::Daemon, log};

const PATIENCE: Duration = Duration::from_secs(24 * 60 * 60);

impl StoppedJob {
    /// None for a job load protection stopped, which this machine reruns.
    fn cut_off(&self) -> Option<CutOffJob> {
        Some(CutOffJob {
            run: self.run.clone(),
            job: self.id,
            handle: self.handle.clone(),
            name: self.name.clone(),
            cut_off_by: self.cut_off_by.clone()?,
            stopped_at: self.stopped_at,
            source: self.source.clone(),
        })
    }
}

impl Runner {
    /// Forgets each one the hub keeps, so this machine never reruns it again.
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
        for (_, job) in cut_off {
            self.forget_job_rerun(job).await?;
        }
        Ok(())
    }

    pub async fn rerun_stopped_jobs(&self, daemon: &dyn Daemon) -> Result<()> {
        if !self.jobs.take_reruns_read() {
            return Ok(());
        }
        self.rerun_recorded_jobs(daemon).await
    }

    pub(super) async fn rerun_recorded_jobs(&self, daemon: &dyn Daemon) -> Result<()> {
        let mut reran = Vec::new();
        let settled = self.settle_reruns(daemon, &mut reran).await;
        join_all(reran.iter().map(|job| self.tell_reran(daemon, job))).await;
        let reran: Vec<String> = reran.iter().map(ToString::to_string).collect();
        self.notify_reruns(&reran).await;
        settled
    }

    /// Rerun the recorded jobs whose forge lets it, adding them to `reran`,
    /// and forget each that needs no further try. Whoever hears of the reruns
    /// hears after it, so a slow hub delays no other rerun.
    async fn settle_reruns(&self, daemon: &dyn Daemon, reran: &mut Vec<RerunJob>) -> Result<()> {
        let _rerunning = self.claims.take(Wanted::sole(ClaimKind::JobReruns)).await?;
        for job in self.stopped_jobs().await? {
            let rerun = self.rerun(&job).await;
            if let Ok(JobRerun::Rerun) = &rerun {
                reran.push(job.reran());
            }
            if self.rerun_settled(daemon, &job, rerun).await {
                self.forget_job_rerun(job).await?;
            }
        }
        Ok(())
    }

    async fn stopped_jobs(&self) -> Result<Vec<StoppedJob>> {
        Ok(records::stopped(&self.store.state()))
    }

    async fn rerun(&self, job: &StoppedJob) -> Result<JobRerun> {
        let forge = self.forges.item_forge(&job.run).await?;
        let account = self.forges.user_account();
        forge
            .rerun_job(&account, &job.run, job.id, job.handle.as_deref())
            .await
    }

    pub async fn rerun_cut_off(&self, job: &CutOffJob) -> Result<CutOffRerun> {
        let forge = self.forges.item_forge(&job.run).await?;
        let account = self.forges.user_account();
        if !account.has_login(&forge) {
            return Ok(CutOffRerun::NoLogin);
        }
        let outcome = forge
            .rerun_job(&account, &job.run, job.job, job.handle.as_deref())
            .await?;
        Ok(match outcome {
            JobRerun::Rerun => CutOffRerun::Rerun,
            JobRerun::Unfinished => CutOffRerun::Unfinished,
            JobRerun::Settled => CutOffRerun::Settled,
        })
    }

    /// Past [`PATIENCE`], it tells the machine's owner and agents.
    async fn rerun_settled(
        &self,
        daemon: &dyn Daemon,
        job: &StoppedJob,
        rerun: Result<JobRerun>,
    ) -> bool {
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
        let message =
            format!("CI job {name} of {run}, which Shoal stopped, was not rerun: {failure}");
        self.tell_runner_needs(daemon, message, format!("Rerun {run} on its forge"))
            .await;
        true
    }

    async fn forget_job_rerun(&self, job: StoppedJob) -> Result<()> {
        self.store.write(move |tx| records::forget(tx, &job)).await
    }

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
