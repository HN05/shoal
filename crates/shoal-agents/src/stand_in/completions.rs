//! The work of the spaces a test records, which records no completion or
//! blocker of the spaces' own.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Completion;
use shoal_protocol::progress::Progress;
use shoal_protocol::space_names::SpaceSelector;

use super::Recorded;
use crate::daemon::Completions;

impl Completions for Recorded {
    fn completion<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Option<Completion>>> {
        Box::pin(async { Ok(None) })
    }

    fn reopen_for_resume<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if self
                .check_reopen_gate
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                let agents = self.service();
                let gate = tokio::time::timeout(
                    std::time::Duration::from_secs(60),
                    agents.claim_admission(),
                )
                .await
                .expect("reopening must run outside admission")
                .unwrap();
                gate.release().await.unwrap();
            }
            let settled = self.settled.lock().unwrap().len();
            self.reopened.lock().unwrap().push((id.clone(), settled));
        })
    }

    fn space_blocked<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    fn space_progress<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<Progress>>> {
        Absent.space_progress(selector)
    }
}
