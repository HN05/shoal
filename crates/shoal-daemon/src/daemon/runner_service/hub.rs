//! The hub the runner hands the CI jobs this machine cut off, and reports
//! the waiting ones to.

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{
    pool::{HeardRevision, JobLowerBound, JobReport},
    reruns::{CutOffJob, RerunJob},
};
use shoal_runner::daemon::Hub;

use crate::daemon::Manager;

impl Hub for Manager {
    fn hand_cut_off_jobs(&self, jobs: Vec<CutOffJob>) -> BoxFuture<'_, Result<bool>> {
        Box::pin(self.hub.hand_cut_off_jobs(self, jobs))
    }

    fn tell_job_stopped(&self, bound: JobLowerBound) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.hub.tell_job_stopped(self, bound))
    }

    fn tell_rerun<'a>(&'a self, job: &'a RerunJob) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.hub.tell_rerun(self, job))
    }

    fn report_jobs(
        &self,
        report: JobReport,
        heard: Option<HeardRevision>,
    ) -> BoxFuture<'_, Result<Option<Vec<SpaceId>>>> {
        Box::pin(self.hub.report_jobs(self, report, heard))
    }

    fn pool_revision_heard(&self) -> Option<HeardRevision> {
        self.hub.pool_revision_heard()
    }
}
