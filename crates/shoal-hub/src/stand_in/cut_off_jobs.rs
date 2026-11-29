//! The reruns of CI jobs other machines cut off, which find what a test
//! gives.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::hub::reruns::{CutOffJob, CutOffRerun};

use super::Recorded;
use crate::daemon::CutOffJobs;

impl CutOffJobs for Recorded {
    fn rerun_cut_off<'a>(&'a self, _: &'a CutOffJob) -> BoxFuture<'a, Result<CutOffRerun>> {
        let rerun = self.rerun.lock().unwrap().unwrap_or(CutOffRerun::NoLogin);
        Box::pin(async move { Ok(rerun) })
    }
}
