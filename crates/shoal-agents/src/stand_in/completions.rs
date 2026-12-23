//! The work of the spaces a test records, which records no completion or
//! blocker of the spaces' own.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::foreign_follow_ups::ForeignFollowUps;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{Completion, Space};
use shoal_store::Write;

use super::Recorded;
use crate::daemon::{CompletionRecords, Completions, Reopening};

/// The follow-ups of a withdrawal the stand-in recorded for the space.
#[derive(Debug, PartialEq)]
pub(crate) struct Reopened(pub(crate) SpaceId);

impl Completions for Recorded {
    fn completion<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Option<Completion>>> {
        Box::pin(async { Ok(None) })
    }

    fn prepare_reopen<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Reopening>> {
        Box::pin(async move {
            let agents = self.service();
            if self
                .check_reopen_gate
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                let gate = tokio::time::timeout(
                    std::time::Duration::from_secs(60),
                    agents.claim_admission(),
                )
                .await
                .expect("a reopen must prepare outside admission")
                .unwrap();
                gate.release().await.unwrap();
            }
            let claim = agents.claims.space_items([id]).await?;
            let space = shoal_protocol::test_support::chat(id.as_str(), None, "chat", "/".as_ref());
            Ok(Reopening {
                claim: Some(claim),
                space: Some(space),
            })
        })
    }

    fn follow_up_reopen(&self, follow_ups: ForeignFollowUps) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let Reopened(id) = follow_ups.into_inner().expect("the stand-in's follow-ups");
            let settled = self.settled.lock().unwrap().len();
            self.reopened.lock().unwrap().push((id, settled));
        })
    }

    fn space_blocked<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }
}

impl CompletionRecords for Recorded {
    fn reopen_for_resume(&self, _: &Write<'_>, space: &Space) -> Result<ForeignFollowUps> {
        Ok(ForeignFollowUps::new(Reopened(space.id.clone())))
    }
}
