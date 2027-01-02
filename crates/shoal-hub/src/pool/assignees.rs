use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::{bid_ids::BidId, member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::pool::{CarriedLogin, PooledTask};
use shoal_store::Write;

use super::records;
use crate::{
    Hub,
    daemon::{Daemon, LeftPool, LinkRecords},
};

impl Hub {
    /// Settling repeats safely.
    pub(super) async fn settle_pooled(&self, daemon: &dyn Daemon, sent: Option<PooledTask>) {
        if let Some(task) = sent.filter(|task| !task.issues.is_empty()) {
            (daemon.pooled_assignees())
                .settle_pooled_assignees(&task.space, &task.name)
                .await;
        }
    }

    pub(super) async fn release_left(&self, daemon: &dyn Daemon, left: Option<LeftPool>) {
        if let Some(left) = left {
            daemon
                .pooled_assignees()
                .release_pooled_assignees(left)
                .await;
        }
    }

    /// Held while a grant carries the assignees, so the hub adds
    /// none of the user's logins that the grant misses.
    pub(super) async fn hold_assignees(&self, space: &SpaceId) -> Result<Claim> {
        let issues = (self.pool_entry(space).await?.into_iter())
            .flat_map(|entry| entry.task.issues)
            .map(|url| url.url().to_owned());
        let wanted = Wanted::exclusive(ClaimKind::IssueAssignees, issues);
        self.claims.take(wanted).await
    }

    /// Call this once this machine recorded the space and before it confirms
    /// the grant, after which the hub forgets the logins.
    pub(super) async fn take_on_assignees(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        carried: &[CarriedLogin],
    ) -> Result<()> {
        if carried.is_empty() {
            return Ok(());
        }
        daemon
            .granted_assignees()
            .take_on_pooled_assignees(space, carried.to_vec())
            .await
    }
}

pub(super) fn carry(
    tx: &Write<'_>,
    links: &dyn LinkRecords,
    task: PooledTask,
) -> Result<PooledTask> {
    let assignees = links.grant_issues(tx, &task.space)?;
    if assignees == task.assignees {
        return Ok(task);
    }
    let task = PooledTask { assignees, ..task };
    records::keep_task(tx, &task)?;
    Ok(task)
}

pub(super) fn confirm(
    tx: &Write<'_>,
    links: &dyn LinkRecords,
    (space, (machine, bid)): (&SpaceId, (&MemberId, Option<&BidId>)),
    recorded: bool,
) -> Result<Option<LeftPool>> {
    let state = tx.state();
    if records::pooled(&state, space) && !records::grants_to(&state, space, (machine, bid)) {
        return Ok(None);
    }
    let entry = records::entry_of(&state, space);
    if !records::confirm(tx, space, machine, recorded)? {
        return Ok(None);
    }
    match entry {
        Some(entry) => confirmed(tx, links, &entry.task, recorded),
        None => Ok(None),
    }
}

fn confirmed(
    tx: &Write<'_>,
    links: &dyn LinkRecords,
    task: &PooledTask,
    recorded: bool,
) -> Result<Option<LeftPool>> {
    if recorded {
        links.hand_over_issues(tx, &task.space)?;
        return Ok(None);
    }
    links.release_issues(tx, task)
}

#[cfg(test)]
mod tests;
