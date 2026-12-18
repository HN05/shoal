//! The approval requests proposals and pushes wait for, the alerts that
//! tell how they went, the gate agent, and the reviews a new PR and a PR
//! merge wait for, as links reach them.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_forge::updates::ReviewSync;
use shoal_ids::space_ids::SpaceId;
use shoal_links::daemon::{Alerts, Approvals, Gate, Reviews};
use shoal_refs::CommitId;
use shoal_reviews::required;

use crate::{
    config::Effective,
    daemon::{
        Manager,
        alerts::{About, AlertKind},
        approvals::ApprovalRequest,
        scope::Caller,
    },
    forge::{ci::commit_status::CommitStatus, items::reference::ItemRef},
    model::Workspace,
};

impl Approvals for Manager {
    fn announce<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()> {
        Box::pin(self.coordination.notify_approval(self, request))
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

    fn notify_about(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()> {
        Box::pin(self.coordination.notify_about(self, about, kind, message))
    }
}

impl Gate for Manager {
    fn ensure_gate_hears<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.gate.ensure_gate_hears(self, request))
    }
}

impl Reviews for Manager {
    fn merge_review_required(&self, settings: &Effective, caller: &Caller) -> bool {
        required::Gate::Merge.holds(settings, caller)
    }

    fn require_merge_review<'a>(
        &'a self,
        owner: &'a Workspace,
        head: &'a CommitId,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.reviews
                .check_reviewed(self, owner, required::Gate::Merge, head),
        )
    }

    fn pull_reviewer<'a>(&'a self, url: &'a ItemRef) -> BoxFuture<'a, Result<Option<Workspace>>> {
        Box::pin(self.reviews.pull_reviewer(self, url))
    }

    fn require_pr_review<'a>(
        &'a self,
        workspace: &'a Workspace,
        head: &'a CommitId,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.reviews
                .check(self, workspace, required::Gate::Pr, head, caller),
        )
    }

    fn head_status<'a>(
        &'a self,
        owner: &'a Workspace,
        head: &'a CommitId,
    ) -> BoxFuture<'a, Result<Option<CommitStatus>>> {
        Box::pin(self.reviews.head_status(self, owner, head))
    }

    fn synced_activity(&self, id: &SpaceId, pull: &ItemRef) -> Option<ReviewSync> {
        self.reviews.synced_activity(id, pull)
    }

    fn sync_published<'a>(
        &'a self,
        owner: &'a SpaceId,
        pull: &'a ItemRef,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.reviews.sync_pull(self, owner, pull))
    }
}
