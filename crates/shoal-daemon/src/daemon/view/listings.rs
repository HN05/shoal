//! The listings that read the view: what the subscription topics carry,
//! for one caller.
use anyhow::Result;
use shoal_daemon_base::callers::reach::{Need, Question};
use shoal_protocol::model::Workdir;
use shoal_protocol::subscriptions::records::Record;

use crate::daemon::{Manager, scope::Caller};
use crate::model::Space;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::Alert;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::{Thread, ThreadState};

impl Manager {
    /// The spaces for which `caller` answers yes to `question`, as the view
    /// holds them after the latest commit: the workspaces by name, then the
    /// chats in start order, the caller's own subtree first.
    pub(crate) async fn shown_spaces(
        &self,
        caller: &Caller,
        question: Question,
    ) -> Result<Vec<Space>> {
        let current = self.view.current().await?;
        let visible = (self.coordination)
            .visible_space_ids(self, caller, Need::reading(question))
            .await?;
        let mut spaces: Vec<Space> = (current.records.members())
            .filter_map(|member| match &member.record {
                Record::Space(record) => Some(&record.space),
                _ => None,
            })
            .filter(|space| {
                visible
                    .as_ref()
                    .is_none_or(|visible| visible.contains(&space.id))
            })
            .cloned()
            .collect();
        spaces.sort_by(|a, b| listed_order(a).cmp(&listed_order(b)));
        shoal_coordination::scope::own_subtree_first(&mut spaces, &caller.space_id);
        Ok(spaces)
    }
}

impl Manager {
    /// The threads in `state` that the space `selector` names takes part
    /// in, or every such thread, oldest first, as the view holds them after
    /// the latest commit.
    pub(crate) async fn shown_threads(
        &self,
        selector: Option<&SpaceSelector>,
        state: ThreadState,
    ) -> Result<Vec<Thread>> {
        let space = match selector {
            Some(selector) => Some(self.spaces.select_space_id(selector).await?),
            None => None,
        };
        let current = self.view.current().await?;
        let mut threads: Vec<Thread> = (current.records.members())
            .filter(|member| {
                space
                    .as_ref()
                    .is_none_or(|space| member.spaces.contains(space))
            })
            .filter_map(|member| match &member.record {
                Record::Thread(thread) => Some(Thread::clone(thread)),
                _ => None,
            })
            .filter(|thread| match state {
                ThreadState::Open => thread.resolution.is_none(),
                ThreadState::Resolved => thread.resolution.is_some(),
                ThreadState::All => true,
            })
            .collect();
        threads.sort_by_key(|thread| thread.id);
        Ok(threads)
    }
}

impl Manager {
    /// The requests the space `selector` names made, proposed or decides,
    /// or every request, in the order they were made, as the view holds
    /// them after the latest commit.
    pub(crate) async fn shown_approvals(
        &self,
        selector: Option<&SpaceSelector>,
    ) -> Result<Vec<ApprovalRequest>> {
        let space = match selector {
            Some(selector) => Some(self.spaces.select_space_id(selector).await?),
            None => None,
        };
        let current = self.view.current().await?;
        let mut requests: Vec<ApprovalRequest> = (current.records.members())
            .filter(|member| {
                space
                    .as_ref()
                    .is_none_or(|space| member.spaces.contains(space))
            })
            .filter_map(|member| match &member.record {
                Record::Approval(request) => Some(ApprovalRequest::clone(request)),
                _ => None,
            })
            .collect();
        requests.sort_by_key(|request| request.order);
        Ok(requests)
    }

    /// This machine's alerts, in the order it recorded them, each with the
    /// space it is for, none for the user's, as the view holds them after
    /// the latest commit.
    pub(crate) async fn shown_alerts(&self) -> Result<Vec<(Option<SpaceId>, Alert)>> {
        let current = self.view.current().await?;
        let mut alerts: Vec<(Option<SpaceId>, Alert)> = (current.records.members())
            .filter_map(|member| match &member.record {
                Record::Alert(alert) => Some((member.spaces.first().cloned(), alert.clone())),
                _ => None,
            })
            .collect();
        alerts.sort_by_key(|(_, alert)| alert.seq);
        Ok(alerts)
    }
}

/// Where `space` comes in a listing: a workspace by its name, then a chat
/// by its start.
fn listed_order(space: &Space) -> (bool, Option<&str>, impl Ord + '_) {
    let workspace = matches!(space.workdir, Workdir::Worktree(_));
    let name = workspace.then(|| space.name.as_str());
    (
        !workspace,
        name,
        (space.started_at, space.number, &space.id),
    )
}
