use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::hub::reruns::{CutOffJob, CutOffRerun, RerunJob};

use super::Recorded;
use crate::daemon::CutOffJobs;

impl CutOffJobs for Recorded {
    fn rerun_cut_off<'a>(&'a self, _: &'a CutOffJob) -> BoxFuture<'a, Result<CutOffRerun>> {
        let rerun = self.rerun.lock().unwrap().unwrap_or(CutOffRerun::NoLogin);
        Box::pin(async move { Ok(rerun) })
    }

    fn report_rerun<'a>(&'a self, job: &'a RerunJob) -> BoxFuture<'a, Result<()>> {
        self.reran.lock().unwrap().push(job.clone());
        Box::pin(async { Ok(()) })
    }
}
