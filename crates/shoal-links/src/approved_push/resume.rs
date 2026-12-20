use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_daemon_base::log;

use super::operation::{self, ApprovedPush};
use crate::Links;

impl Links {
    /// Start a worker for each approved push an earlier daemon run left,
    /// which takes the push from its recorded state.
    pub async fn resume_approved_pushes(self: &Arc<Self>) {
        let pushes = match operation::all(&self.store.state()) {
            Ok(pushes) => pushes,
            Err(error) => return log!("interrupted approved pushes not read: {error:#}"),
        };
        for push in pushes.into_iter().filter(|push| !push.claimed) {
            let id = push.id;
            if let Err(error) = self.resume_approved_push(push).await {
                log!("approved push {id} not resumed: {error:#}");
            }
        }
    }

    async fn resume_approved_push(self: &Arc<Self>, push: ApprovedPush) -> Result<()> {
        let (id, records) = (push.id, self.records.clone());
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [format!("approved-push:{id}")]);
        let restarted = (self.claims)
            .try_take_recorded(wanted, move |tx, claim| {
                operation::restart(tx, records.approvals(), id, claim.into())
            })
            .await?;
        let Some((claim, push)) = restarted else {
            return Ok(());
        };
        let workspace = &push.record.workspace;
        (self.start_approved_push_worker(id, claim, workspace, None))
            .await
            .map(drop)
    }
}
