//! What a workspace branch's local merge checks report to its watch.
use anyhow::Result;
use shoal_daemon_base::file_access::stalled_check;
use shoal_forge::updates::{MergeCheck, Snapshot};
use shoal_forge_types::{
    items::{
        link::{LinkKind, Selection},
        reference::ItemRef,
    },
    updates::{Update, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::ConflictCheck;
use shoal_refs::BranchName;

use super::changes::queue_update;
use crate::{Links, daemon::Daemon};

/// How many conflicting paths a branch conflict message names; `shoal
/// conflicts` lists them all.
const MAX_LISTED_FILES: usize = 10;

/// What a workspace branch's local check reports: every conflict, or only
/// sensitive files changed on both sides while a linked PR's forge reports
/// its conflicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchReport {
    Conflicts,
    ChangedOnBothSides,
}

/// What the branch of a space following `items` reports.
pub fn branch_report(items: &[ItemRef]) -> BranchReport {
    if items.iter().any(|item| item.kind() == LinkKind::Pr) {
        BranchReport::ChangedOnBothSides
    } else {
        BranchReport::Conflicts
    }
}

/// A workspace branch's local merge check as `report` keeps it, observed
/// like PR mergeability. A check its files' stall ended reports nothing.
pub fn branch_conflicts(check: Result<ConflictCheck>, report: BranchReport) -> Snapshot {
    match check {
        Err(error) if stalled_check(&error) => Snapshot::merge_check_put_off(),
        check => Snapshot::merge_check(check.map(|check| MergeCheck {
            conflict: conflict_message(&check, report),
            head: check.head,
            base: check.target_commit,
        })),
    }
}

/// The conflicts `report` keeps of the check, naming the first paths of
/// each kind; `None` when there are none.
fn conflict_message(check: &ConflictCheck, report: BranchReport) -> Option<String> {
    let conflicts = (report == BranchReport::Conflicts && check.conflicts)
        .then(|| format!("Conflicts with {}: {}", check.target, listed(&check.files)));
    let changed = &check.changed_on_both_sides;
    let both = (!changed.is_empty()).then(|| {
        let target = &check.target;
        format!("Changed on both sides with {target}: {}", listed(changed))
    });
    let parts: Vec<String> = conflicts.into_iter().chain(both).collect();
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// The first of `files`, and how many more there are.
fn listed(files: &[String]) -> String {
    let mut listed = files[..files.len().min(MAX_LISTED_FILES)].join(", ");
    if files.len() > MAX_LISTED_FILES {
        listed.push_str(&format!(" and {} more", files.len() - MAX_LISTED_FILES));
    }
    listed
}

/// Whether a wait also reports the workspace branch's local conflicts with
/// its base, as [`branch_report`] decides: only an unfiltered wait.
pub fn watches_branch(selection: &Selection) -> bool {
    selection.input.is_none() && selection.kind.is_none()
}

impl Links {
    /// Queue a merge conflict of the workspace `id`'s `branch` that a check
    /// outside its watch found, such as one against another space's branch,
    /// telling `message`.
    pub async fn queue_branch_conflict(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        branch: &BranchName,
        message: String,
    ) -> Result<()> {
        let update = Update {
            url: branch.to_string(),
            kind: UpdateKind::MergeConflict,
            message,
            delivery: uuid::Uuid::new_v4().to_string(),
            check: None,
            workspace: None,
        };
        let id = id.to_owned();
        let follow_ups = (self.store)
            .write(move |tx| queue_update(tx, &id, update))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }
}
