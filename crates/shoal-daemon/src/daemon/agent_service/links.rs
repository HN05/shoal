//! The links and watches that follow an agent's work.
use crate::daemon::Manager;
use crate::daemon::scope::Caller;
use crate::forge::items::issue::IssueDetails;
use crate::forge::items::link::LinkKind;
use crate::forge::items::reference::ItemInput;
use crate::model::{Relation, Space, Workspace};
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Links;
use shoal_agents::queue::wake::UpdateCheck;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::links::issue::Claim;
use shoal_protocol::protocol::ItemContext;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::CommitId;

impl Links for Manager {
    fn settle_agent(&self, id: &SpaceId) {
        self.links.agent_settles().request(id);
    }

    fn acknowledge_item_updates<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        deliveries: Vec<String>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.links
                .acknowledge_pr_updates(self, selector, deliveries),
        )
    }

    fn agent_updates_recorded<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.agent_updates_recorded(id))
    }

    fn wake_due<'a>(
        &'a self,
        space: &'a Space,
        hooked: Option<&'a ExecutionId>,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.wake_due(space, hooked))
    }

    fn check_updates<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<UpdateCheck>> {
        Box::pin(self.check_updates(selector))
    }

    fn restart_watches<'a>(
        &'a self,
        id: &'a SpaceId,
        stop: tokio::sync::watch::Receiver<bool>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.links.restart_watches(self, id, stop))
    }

    fn current_head<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<CommitId>> {
        Box::pin(shoal_daemon_base::workspace_heads::current_head(workspace))
    }

    fn link_item<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        kind: LinkKind,
        item: &'a ItemInput,
        relation: Relation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<String>>> {
        Box::pin(async move {
            let linked = (self.links)
                .link_item(
                    self,
                    selector,
                    kind,
                    item,
                    relation,
                    None,
                    Claim::Sole,
                    caller,
                )
                .await?;
            Ok(linked.warnings)
        })
    }

    fn issue_details<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        closed: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<IssueDetails>> {
        Box::pin(
            self.links
                .issue_details(self, context, item, closed, caller),
        )
    }
}
