//! The hub, which keeps the cut-off jobs and ranks this machine as a test
//! records.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::{hub::reruns::CutOffJob, model::Repository};

use super::Recorded;
use crate::daemon::Hub;

impl Hub for Recorded {
    fn hand_cut_off_jobs(&self, jobs: Vec<CutOffJob>) -> BoxFuture<'_, Result<bool>> {
        let mut handed = self.handed.lock().unwrap();
        let kept = handed.as_mut().map(|handed| handed.extend(jobs)).is_some();
        Box::pin(async move { Ok(kept) })
    }

    fn rank_job<'a>(&'a self, _: &'a Repository) -> BoxFuture<'a, Result<usize>> {
        let rank = self.rank.lock().unwrap().clone();
        Box::pin(async move {
            match rank {
                Some(rank) => rank.map_err(anyhow::Error::msg),
                None => std::future::pending().await,
            }
        })
    }
}
