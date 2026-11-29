//! A machine with no stopped work.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_protocol::saved::SavedSummary;

use crate::daemon::Saved;

/// No work here is stopped.
pub(super) struct NothingSaved;

impl Saved for NothingSaved {
    fn saved_summaries<'a>(
        &'a self,
        _: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<Vec<SavedSummary>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}
