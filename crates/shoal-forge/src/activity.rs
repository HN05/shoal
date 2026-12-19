pub mod changes;
pub mod status;
pub mod view;

use anyhow::Result;

use crate::{
    ci::{
        checks::Checks,
        run_view::{RunViewRequests, RunViewSteps},
        runs::Runs,
    },
    transport::account::Account,
    updates::{FailedJob, MAX_LISTED_JOBS, Snapshot},
};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    capability::Capability,
    ci::{
        JobState,
        job_failure::JobFailure,
        run_action::Run,
        run_view::{RunJob, stopped_run_state},
    },
    items::reference::ItemNumber,
    numbers::{IssueNumber, PullNumber},
    updates::{SnapshotKind, SnapshotState},
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Activity {
    async fn refresh_checks(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
        snapshot: &mut Snapshot,
    );

    async fn issue_activity(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Snapshot>;

    async fn pr_activity(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Snapshot>;
}

#[shoal_forge_derive::extension(pub ActivityRequests, pub(crate) ActivitySteps)]
impl ForgeRepo {
    pub async fn refresh_head_checks(
        &self,
        account: &Account,
        number: PullNumber,
        mut snapshot: Snapshot,
    ) -> Result<Snapshot> {
        self.kind()
            .refresh_checks(self, account, number, &mut snapshot)
            .await;
        snapshot.complete()
    }

    pub async fn item_activity(
        &self,
        account: &Account,
        item: &shoal_forge_types::items::reference::ItemRef,
        known: Option<&Snapshot>,
    ) -> Result<Snapshot> {
        match item.number() {
            ItemNumber::Issue(number) => self.issue_activity(account, number).await,
            ItemNumber::Pr(number) => self.activity(account, number).await,
            ItemNumber::Run(_) => self.run_activity(account, item, known).await,
        }
    }

    pub async fn issue_activity(&self, account: &Account, number: IssueNumber) -> Result<Snapshot> {
        self.kind()
            .issue_activity(self, account, number)
            .await?
            .complete()
    }

    pub async fn activity(&self, account: &Account, number: PullNumber) -> Result<Snapshot> {
        self.kind()
            .pr_activity(self, account, number)
            .await?
            .complete()
    }

    async fn run_activity(
        &self,
        account: &Account,
        run: &shoal_forge_types::items::reference::ItemRef,
        known: Option<&Snapshot>,
    ) -> Result<Snapshot> {
        let run = self.view_run(account, run).await?;
        // A run held for approval has yet to run, whatever state the forge gives
        // it, so its watch goes on.
        let state = match run.waiting {
            true => SnapshotState::Waiting,
            false => run.state.into(),
        };
        let mut snapshot = Snapshot::of(SnapshotKind::Run, Some(state));
        snapshot.finish = run.finish.clone();
        if state == SnapshotState::Failed {
            match known.filter(|known| snapshot.same_finish(known)) {
                Some(known) => snapshot.keep_failure(known),
                None => self.read_failure(account, &run, &mut snapshot).await?,
            }
        }
        Ok(snapshot)
    }

    async fn read_failure(
        &self,
        account: &Account,
        run: &Run,
        snapshot: &mut Snapshot,
    ) -> Result<()> {
        let jobs = self.jobs_of(account, run).await?;
        snapshot.state = Some(stopped_run_state(&jobs).into());
        snapshot.failed_jobs = self.failed_jobs(account, run, &jobs).await;
        Ok(())
    }

    async fn failed_jobs(&self, account: &Account, run: &Run, jobs: &[RunJob]) -> Vec<FailedJob> {
        let failed = jobs.iter().filter(|job| job.state == JobState::Failed);
        let mut failed_jobs = Vec::new();
        for (index, job) in failed.enumerate() {
            let failure = match index < MAX_LISTED_JOBS {
                true => self.job_failure(account, run, job).await,
                false => JobFailure::default(),
            };
            failed_jobs.push(FailedJob {
                name: job.name.clone(),
                failure,
            });
        }
        failed_jobs
    }

    async fn job_failure(&self, account: &Account, run: &Run, job: &RunJob) -> JobFailure {
        let listed = self.kind().listed_failed_step(self, account, job.id).await;
        let log = match self.supports(Capability::ReadJobLogs) {
            true => (self.kind().run_job_log(self, account, run, job).await).ok(),
            false => None,
        };
        match log {
            Some(log) => self.kind().job_failure(&log.text, listed),
            None => JobFailure {
                step: listed,
                ..JobFailure::default()
            },
        }
    }
}

#[cfg(test)]
mod tests;
