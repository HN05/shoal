use std::sync::Arc;

use anyhow::{Context, Result, bail};
use shoal_daemon_base::claims::ClaimId;
use shoal_protocol::{
    approvals::{DecisionStatus, ProposalDecision, Target},
    protocol::operations::{Ended, Failure},
    time::UnixTime,
};
use shoal_store::operations::OperationId;

use super::{
    decide::{Decided, Event},
    finish,
    operation::{self, Stepped},
    record::ApprovedPushRecord,
};
use crate::{
    Links,
    daemon::Daemon,
    pushes::{published_head, track_pushed_branch},
    space::LinkSpace,
};

impl Links {
    /// Decide the request of the approved push `id`, whose remote has the
    /// push, as the daemon run that holds `claim` for it.
    pub(super) async fn decide_pushed_request(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        id: OperationId,
        claim: ClaimId,
        record: &ApprovedPushRecord,
    ) -> Result<Ended> {
        let items = self.claims.space_items([&record.workspace]).await?;
        let decided = (self.decide_pushed(daemon, record).await).map_err(|error| Failure::Failed {
            message: format!("{error:#}"),
        });
        let records = self.records.clone();
        let stepped = (self.store)
            .write(move |tx| {
                let event = Event::Decided(decided.as_ref());
                operation::conclude(tx, records.approvals(), id, claim, &event)
            })
            .await?;
        drop(items);
        let Stepped::Ended { record, ending } = stepped else {
            bail!("approved push {id} did not end with the decision of its request");
        };
        Ok(finish::ended(self, daemon, &record, ending).await)
    }

    async fn decide_pushed(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        record: &ApprovedPushRecord,
    ) -> Result<Decided> {
        let mut request = self
            .approval_by_key(&record.approval)
            .await?
            .filter(|request| request.status == DecisionStatus::Pending)
            .context("the approval request was decided meanwhile")?;
        let workspace = daemon
            .spaces()
            .find_space(&record.workspace)
            .await?
            .and_then(|space| space.into_workspace().ok())
            .context("the workspace that asked for the push is gone")?;
        track_pushed_branch(&workspace, &record.push).await;
        if let Some(head) = published_head(&record.push) {
            self.post_pushed_statuses(daemon, &workspace, head).await;
        }
        let workspace = LinkSpace::from(workspace);
        let (mut request, message) = match request.target {
            Target::PrOpen => {
                let decision = ProposalDecision::default();
                self.approve_proposal(daemon, request, Some(&workspace), &decision)
                    .await?
            }
            _ => {
                request.status = DecisionStatus::Approved;
                request.decided_at = Some(UnixTime::now());
                let message = format!(
                    "Approval {} to {} was approved: Shoal pushed it.",
                    request.number.approval(),
                    request.subject()
                );
                (request, message)
            }
        };
        request.operation = None;
        Ok(Decided { request, message })
    }
}
