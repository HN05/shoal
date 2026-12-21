use anyhow::Result;
use shoal_daemon_base::log;
use shoal_forge::{ci::statuses::StatusRequests, updates::Snapshot};
use shoal_forge_types::{
    ForgeRepo,
    activity::status::CheckResult,
    ci::commit_status::CommitStatus,
    items::{link::LinkKind, reference::ItemRef},
    updates::SnapshotState,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Workspace;
use shoal_refs::CommitId;

use crate::{Links, daemon::Daemon};

mod attested;
mod review;

pub(crate) use attested::AttestedStatuses;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolledHead {
    pub pr: ItemRef,
    pub head: CommitId,
    pub local_branch: Option<shoal_refs::BranchName>,
    pub checks: Vec<CheckResult>,
}

impl PolledHead {
    pub fn of(pr: &ItemRef, snapshot: &Snapshot) -> Option<Self> {
        let open = pr.kind() == LinkKind::Pr && snapshot.state() == Some(SnapshotState::Open);
        let head = snapshot.head().filter(|_| open)?;
        Some(Self {
            pr: pr.clone(),
            head: head.clone(),
            local_branch: snapshot.local_head_branch.clone(),
            checks: snapshot.head_checks().collect(),
        })
    }
}

/// The forge's checks carry no link, so a change of link alone posts
/// nothing.
pub fn status_to_post(
    wanted: Option<CommitStatus>,
    checks: &[CheckResult],
) -> Option<CommitStatus> {
    let wanted = wanted?;
    let shown = (checks.iter()).find(|check| check.name == wanted.context);
    let current = shown.is_some_and(|check| {
        wanted.state.shows(check.result) && check.description.as_ref() == Some(&wanted.description)
    });
    (!current).then_some(wanted)
}

impl Links {
    pub(crate) async fn post_polled_statuses(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        heads: Vec<PolledHead>,
    ) {
        for head in heads {
            if let Err(error) = self.post_polled_head_statuses(daemon, id, &head).await {
                log!(
                    "could not post the statuses of {} at {}: {error:#}",
                    head.pr,
                    head.head.short()
                );
            }
        }
    }

    pub(crate) async fn post_pushed_statuses(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        head: &CommitId,
    ) {
        let posted = async {
            let forge = self.forges.origin_forge(&workspace.path).await?;
            self.post_attested_statuses(&forge, head, &[]).await;
            (self.post_review_status(daemon, workspace, &forge, head, &[])).await
        };
        if let Err(error) = posted.await {
            log!(
                "could not post the statuses of {} at {}: {error:#}",
                workspace.name,
                head.short()
            );
        }
    }

    async fn post_polled_head_statuses(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        head: &PolledHead,
    ) -> Result<()> {
        let forge = self.forges.item_forge(&head.pr).await?;
        (self.post_attested_statuses(&forge, &head.head, &head.checks)).await;
        self.post_polled_review_status(daemon, id, &forge, head)
            .await
    }

    async fn post_status_where_lacking(
        &self,
        forge: &ForgeRepo,
        head: &CommitId,
        wanted: Option<CommitStatus>,
        checks: &[CheckResult],
    ) -> Result<()> {
        let Some(status) = status_to_post(wanted, checks) else {
            return Ok(());
        };
        let account = self.forges.agent_account();
        forge.post_status(&account, head, &status).await?;
        self.poll_history.changed_commit(forge, head);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
