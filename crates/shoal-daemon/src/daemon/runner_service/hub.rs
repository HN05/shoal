//! The hub the runner hands the CI jobs this machine cut off, and reports
//! the waiting ones to.

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{numbering::Revision, pool::JobReport, reruns::CutOffJob};
use shoal_runner::daemon::Hub;

use crate::daemon::Manager;

impl Hub for Manager {
    fn hand_cut_off_jobs(&self, jobs: Vec<CutOffJob>) -> BoxFuture<'_, Result<bool>> {
        Box::pin(self.hub.hand_cut_off_jobs(self, jobs))
    }

    fn report_jobs(&self, report: JobReport) -> BoxFuture<'_, Result<Option<Vec<SpaceId>>>> {
        Box::pin(self.hub.report_jobs(self, report))
    }

    fn pool_revision_heard(&self) -> Option<Revision> {
        self.hub.pool_revision_heard()
    }
}
