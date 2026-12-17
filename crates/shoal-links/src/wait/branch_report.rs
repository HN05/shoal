use anyhow::Result;
use shoal_daemon_base::file_access::stalled_check;
use shoal_forge::updates::{MergeCheck, Snapshot};
use shoal_forge_types::{
    items::link::Selection,
    updates::{Update, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::ConflictCheck;
use shoal_refs::BranchName;
use shoal_store::State;

use super::changes::queue_update;
use crate::{Links, daemon::Daemon};

const MAX_LISTED_FILES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchReport {
    Conflicts,
    ChangedOnBothSides,
}

pub(super) fn branch_report(state: &State, id: &SpaceId) -> BranchReport {
    if crate::pr::watched_prs(state, id).is_empty() {
        BranchReport::Conflicts
    } else {
        BranchReport::ChangedOnBothSides
    }
}

/// A check its files' stall ended reports nothing.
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

fn listed(files: &[String]) -> String {
    let mut listed = files[..files.len().min(MAX_LISTED_FILES)].join(", ");
    if files.len() > MAX_LISTED_FILES {
        listed.push_str(&format!(" and {} more", files.len() - MAX_LISTED_FILES));
    }
    listed
}

pub fn watches_branch(selection: &Selection) -> bool {
    selection.input.is_none() && selection.kind.is_none()
}

impl Links {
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
