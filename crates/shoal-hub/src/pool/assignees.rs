use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::pool::{CarriedLogin, PooledTask};
use shoal_store::Write;

use super::records;
use crate::{
    Hub,
    daemon::{Daemon, LeftPool, LinkRecords},
};

impl Hub {
    /// As the hub: settle the assignees of the start `sent`, as the links
    /// record them, where it links an issue. Settling repeats safely.
    pub(super) async fn settle_pooled(&self, daemon: &dyn Daemon, sent: Option<PooledTask>) {
        if let Some(task) = sent.filter(|task| !task.issues.is_empty()) {
            (daemon.pooled_assignees())
                .settle_pooled_assignees(&task.space, &task.name)
                .await;
        }
    }

    /// As the hub: take back what a start that `left` the pool without a
    /// claim kept on the forge.
    pub(super) async fn release_left(&self, daemon: &dyn Daemon, left: Option<LeftPool>) {
        if let Some(left) = left {
            daemon
                .pooled_assignees()
                .release_pooled_assignees(left)
                .await;
        }
    }

    /// As the hub: hold the changes to the assignees of the issues of the
    /// pooled start of `space` while a grant carries them, so the hub adds
    /// none of the user's logins that the grant misses.
    pub(super) async fn hold_assignees(&self, space: &SpaceId) -> Result<Claim> {
        let issues = (self.pool_entry(space).await?.into_iter())
            .flat_map(|entry| entry.task.issues)
            .map(|url| url.url().to_owned());
        let wanted = Wanted::exclusive(ClaimKind::IssueAssignees, issues);
        self.claims.take(wanted).await
    }

    /// Take on the user's logins `carried` that the grant of the pooled
    /// start of `space` carries, once this machine recorded the space and
    /// before it confirms the grant, after which the hub forgets them.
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

/// `task`, which the hub just granted, with the user's logins Shoal added to
/// its issues, which its record keeps from now on for the claimer.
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

/// Drop the record of `space` granted to `machine`, which `recorded` its
/// space or refused it, and settle the links' records of its start.
/// Returns what the start left to take back off the forge.
pub(super) fn confirm(
    tx: &Write<'_>,
    links: &dyn LinkRecords,
    (space, machine): (&SpaceId, &MemberId),
    recorded: bool,
) -> Result<Option<LeftPool>> {
    let entry = records::entry_of(&tx.state(), space);
    if !records::confirm(tx, space, machine, recorded)? {
        return Ok(None);
    }
    match entry {
        Some(entry) => confirmed(tx, links, &entry.task, recorded),
        None => Ok(None),
    }
}

/// Settle the links' records of `task`, whose record the claimer's
/// confirmation dropped: a claimer that `recorded` its space takes the
/// assignees over, and otherwise they go as the start left the pool.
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
