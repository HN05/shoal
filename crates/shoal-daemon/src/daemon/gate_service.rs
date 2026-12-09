//! What the gate needs of the rest of the daemon, which [`Manager`] gives
//! it.
use crate::daemon::scope::Caller;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::notifications::About;
use shoal_gate::daemon::{
    Admission, Alerts, Approvals, Daemon, Links, Notices, Permissions, Proposals, Queue,
    Repositories, Requests, Settings, Spaces, Worktrees,
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::config::permissions;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::views::Viewed;
use shoal_refs::CommitId;
use shoal_store::Read;
use shoal_store::Write;

use crate::daemon::{
    Manager,
    agent_queue::{self, OneShotAdmission, Serving},
    alerts::NewAlert,
    approvals::{ApprovalRequest, by_key, gated, proposals::ProposalDecision},
    notifications::Source,
};
use crate::{
    config::Effective,
    forge::items::link::Selection,
    model::{Repository, Space},
    protocol::ItemContext,
};

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn worktrees(&self) -> &dyn Worktrees {
        self
    }

    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn queue(&self) -> &dyn Queue {
        self
    }

    fn alerts(&self) -> &dyn Alerts {
        self
    }

    fn links(&self) -> &dyn Links {
        self
    }

    fn permissions(&self) -> &dyn Permissions {
        self
    }

    fn notices(&self) -> &dyn Notices {
        self
    }

    fn approvals(&self) -> &dyn Approvals {
        self
    }

    fn proposals(&self) -> &dyn Proposals {
        self
    }
}

impl Spaces for Manager {
    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space_by_id(id))
    }
}

impl Worktrees for Manager {
    fn diff_base<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<CommitId>> {
        Box::pin(async move {
            let selector = SpaceSelector::id(id);
            Ok(self.spaces.diff_base(self, &selector).await?.commit)
        })
    }
}

impl Repositories for Manager {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>> {
        Box::pin(self.repositories.repository(id))
    }

    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        Box::pin(std::future::ready(Ok(self.repositories.list())))
    }
}

impl Settings for Manager {
    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(self.repositories.space_settings_in(Some(id)))
    }
}

impl Queue for Manager {
    fn admit<'a>(
        &'a self,
        repository: &'a RepositoryId,
        space: &'a SpaceId,
        after_stop: bool,
        stop: Box<dyn FnOnce() + Send + Sync>,
    ) -> BoxFuture<'a, Result<Box<dyn Admission + 'a>>> {
        Box::pin(async move {
            let queued_after = self.store.read(|db| agent_queue::last_seq(db)).await?;
            let serving = Serving {
                space: space.clone(),
                queued_after,
            };
            let admission =
                (self.agents.agent_queue()).request_oneshot(repository, serving, after_stop, stop);
            Ok(Box::new(QueueAdmission(admission)) as Box<dyn Admission>)
        })
    }

    fn hold_admission(&self, repository: &RepositoryId) {
        self.agents.agent_queue().hold_oneshot(repository);
    }
}

/// A one-shot run's admission in the daemon's agent queue.
struct QueueAdmission<'a>(OneShotAdmission<'a>);

impl Admission for QueueAdmission<'_> {
    fn admitted(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(self.0.admitted())
    }

    fn keep(self: Box<Self>) {
        self.0.keep();
    }
}

impl Alerts for Manager {
    fn tell_space<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, bool> {
        Box::pin(self.coordination.tell_space(self, id, kind, message))
    }

    fn tell_coordinator<'a>(
        &'a self,
        name: &'a SpaceName,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let about = About::space(name, id);
            let alert = NewAlert::shoal(kind, about, message);
            (self.coordination)
                .tell_coordinator(self, alert, false, Source::Daemon)
                .await;
        })
    }
}

impl Links for Manager {
    fn view_items<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Viewed>> {
        Box::pin(async move {
            let target = ItemContext::space(SpaceSelector::id(id)).into();
            let selection = Selection {
                kind: None,
                input: None,
            };
            self.links
                .view_items(self, &target, &selection, false, Caller::root())
                .await
        })
    }
}

impl Permissions for Manager {
    fn permissions<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<permissions::Permissions>> {
        Box::pin(self.coordination.space_permissions(self, id, repository))
    }
}

impl Notices for Manager {
    fn notify(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()> {
        Box::pin(self.coordination.notify_about(self, about, kind, message))
    }
}

impl Approvals for Manager {
    fn approve<'a>(&'a self, allowed: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let shown = Some(allowed.clone());
            let details = ProposalDecision::default();
            (self
                .coordination
                .decide_approval(self, allowed.number, true, shown, details, None))
            .await?;
            Ok(())
        })
    }

    fn announce<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()> {
        Box::pin(self.coordination.notify_approval(self, request))
    }
}

impl Proposals for Manager {
    fn prune_proposal_files<'a>(&'a self, denied: &'a ApprovalRequest) -> BoxFuture<'a, ()> {
        Box::pin(self.links.prune_proposal_files(self, denied))
    }
}

/// The approval requests' records, as the gate reads and changes them in
/// its own transactions.
pub(crate) struct GatedRequests;

impl Requests for GatedRequests {
    fn request(&self, db: &Read<'_>, key: &str) -> Result<Option<ApprovalRequest>> {
        by_key(db, key)
    }

    fn give(&self, tx: &Write<'_>, key: &str) -> Result<bool> {
        gated::give_gate(tx, key)
    }

    fn deciding(&self, db: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
        gated::deciding(db)
    }

    fn stranded(&self, db: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
        gated::stranded(db)
    }

    fn allow(&self, tx: &Write<'_>, key: &str) -> Result<ApprovalRequest> {
        gated::allow(tx, key)
    }

    fn deny(&self, tx: &Write<'_>, key: &str) -> Result<ApprovalRequest> {
        gated::deny(tx, key)
    }

    fn escalate(
        &self,
        tx: &Write<'_>,
        key: &str,
        reason: &str,
        rule: &str,
    ) -> Result<ApprovalRequest> {
        gated::escalate(tx, key, reason, rule)
    }

    fn unjudged(&self, tx: &Write<'_>, key: &str, reason: &str) -> Result<ApprovalRequest> {
        gated::unjudged(tx, key, reason)
    }

    fn unapplied(
        &self,
        tx: &Write<'_>,
        key: &str,
        failure: &str,
    ) -> Result<Option<ApprovalRequest>> {
        gated::unapplied(tx, key, failure)
    }
}

#[cfg(test)]
mod tests;
