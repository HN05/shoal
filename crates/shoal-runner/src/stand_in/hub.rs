use std::sync::atomic::Ordering;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{
    pool::{HeardRevision, JobLowerBound, JobReport},
    reruns::{CutOffJob, RerunJob},
};

use super::Recorded;
use crate::daemon::Hub;

impl Hub for Recorded {
    fn hand_cut_off_jobs(&self, jobs: Vec<CutOffJob>) -> BoxFuture<'_, Result<bool>> {
        let mut handed = self.handed.lock().unwrap();
        let kept = handed.as_mut().map(|handed| handed.extend(jobs)).is_some();
        Box::pin(async move { Ok(kept) })
    }

    fn tell_job_stopped(&self, bound: JobLowerBound) -> BoxFuture<'_, Result<()>> {
        self.bounds.lock().unwrap().push(bound);
        Box::pin(async { Ok(()) })
    }

    fn tell_rerun<'a>(&'a self, job: &'a RerunJob) -> BoxFuture<'a, Result<()>> {
        self.told_reruns.lock().unwrap().push(job.clone());
        match self.hub_hangs.load(Ordering::SeqCst) {
            true => Box::pin(std::future::pending()),
            false => Box::pin(async { Ok(()) }),
        }
    }

    fn report_jobs(
        &self,
        report: JobReport,
        _heard: Option<HeardRevision>,
    ) -> BoxFuture<'_, Result<Option<Vec<SpaceId>>>> {
        self.reports.lock().unwrap().push(report);
        let pooled = self.pooled.lock().unwrap().clone();
        Box::pin(async move { pooled.map_err(anyhow::Error::msg) })
    }

    fn pool_revision_heard(&self) -> Option<HeardRevision> {
        None
    }
}
