//! The scope of the user, which reaches every space and queue entry.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{
    Absent,
    callers::{Caller, Requester},
};
use shoal_protocol::model::{QueueEntry, Space};
use shoal_protocol::space_names::SpaceSelector;

use super::{NOT_HERE, Recorded};
use crate::daemon::Scope;

impl Scope for Recorded {
    fn visible_spaces<'a>(&'a self, _: Option<&'a Caller>) -> BoxFuture<'a, Result<Vec<Space>>> {
        let spaces = self.spaces.lock().unwrap().clone();
        Box::pin(async { Ok(spaces) })
    }

    /// The whole queue, which the user reaches; the stand-in knows no
    /// scope.
    fn reachable_queue<'a>(
        &'a self,
        caller: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<Vec<QueueEntry>>> {
        Box::pin(async move {
            anyhow::ensure!(
                caller.reaches_every_space(),
                "{NOT_HERE}: a scoped caller's queue"
            );
            let daemon = self.daemon();
            self.service().queue_entries(&*daemon).await
        })
    }

    fn workspace_below<'a>(
        &'a self,
        caller: &'a Caller,
        space: &'a mut SpaceSelector,
        refusal: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.workspace_below(caller, space, refusal)
    }
}
