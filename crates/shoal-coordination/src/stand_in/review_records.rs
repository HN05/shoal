//! The reviews' records, which keep only the reviewers' agreements.
use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reviews::ReviewId;
use shoal_store::Write;

use super::Recorded;
use crate::daemon::ReviewRecords;

impl ReviewRecords for Recorded {
    fn joined_review(
        &self,
        tx: &Write<'_>,
        workspace: &SpaceId,
        writer: Option<&SpaceId>,
        starts: bool,
    ) -> Result<Option<ReviewId>> {
        Absent.joined_review(tx, workspace, writer, starts)
    }

    fn record_reviewer_agreement(
        &self,
        _: &Write<'_>,
        review: ReviewId,
        _: i64,
        _: &SpaceId,
    ) -> Result<()> {
        self.0.agreements.lock().unwrap().push(review);
        Ok(())
    }
}
