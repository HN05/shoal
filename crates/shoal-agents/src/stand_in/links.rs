//! The updates a test makes wait for the agents of spaces.
use crate::queue::wake::UpdateCheck;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{Absent, callers::Caller};
use shoal_forge_types::items::{issue::IssueDetails, link::LinkKind, reference::ItemInput};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::model::{Relation, Space, Workspace};
use shoal_protocol::protocol::ItemContext;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::CommitId;
use tokio::sync::watch;

use super::Recorded;
use crate::daemon::Links;

impl Links for Recorded {
    fn wake_due<'a>(
        &'a self,
        space: &'a Space,
        hooked: Option<&'a ExecutionId>,
    ) -> BoxFuture<'a, Result<bool>> {
        let asked = (space.id.clone(), hooked.cloned());
        self.wakes_asked.lock().unwrap().push(asked);
        self.agent_updates_recorded(&space.id)
    }

    fn check_updates<'a>(&'a self, space: &'a SpaceSelector) -> BoxFuture<'a, Result<UpdateCheck>> {
        let updated = (self.updated.lock().unwrap().iter()).any(|id| space.given_id() == Some(id));
        Box::pin(async move {
            Ok(if updated {
                UpdateCheck::Ready
            } else {
                UpdateCheck::Waiting
            })
        })
    }

    fn settle_agent(&self, id: &SpaceId) {
        self.observe_completion("settle");
        self.settled.lock().unwrap().push(id.clone());
    }

    fn acknowledge_item_updates<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        deliveries: Vec<String>,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.acknowledge_item_updates(selector, deliveries)
    }

    fn agent_updates_recorded<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        let updated = self.updated.lock().unwrap().contains(id);
        Box::pin(async move { Ok(updated) })
    }

    fn restart_watches<'a>(
        &'a self,
        id: &'a SpaceId,
        stop: watch::Receiver<bool>,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.restart_watches(id, stop)
    }

    fn current_head<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<CommitId>> {
        Absent.current_head(workspace)
    }

    fn link_item<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        kind: LinkKind,
        item: &'a ItemInput,
        relation: Relation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<String>>> {
        Absent.link_item(selector, kind, item, relation, caller)
    }

    fn issue_details<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        closed: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<IssueDetails>> {
        Absent.issue_details(context, item, closed, caller)
    }
}
