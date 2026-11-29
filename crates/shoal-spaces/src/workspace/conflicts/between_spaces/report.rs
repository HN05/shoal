//! What the check tells of a pair that conflicts, and whom.
use anyhow::Result;
use shoal_daemon_base::{
    alerts::{About, AlertKind, NewAlert},
    notifications::Source,
};

use super::{
    Found,
    sides::{Pair, Side},
};
use crate::{Spaces, daemon::Daemon};

/// How many paths of each kind a report names.
const MAX_LISTED_FILES: usize = 10;

impl Spaces {
    /// Tell the agent of the pair's side here, as a merge conflict of its
    /// branch, and, when that side has an agent of its own, the agent of
    /// the nearest space above it. A side without an agent passes its
    /// update up as it does its other activity.
    pub(super) async fn report_conflict(
        &self,
        daemon: &dyn Daemon,
        pair: &Pair<'_>,
        found: &Found,
    ) -> Result<()> {
        let side = &pair.side.workspace;
        let conflict = conflict(pair.other, found);
        let message = format!("{conflict}. {}", suggestion(pair));
        let branch = &side.branch.branch;
        (daemon
            .watches()
            .queue_branch_conflict(&side.id, branch, message))
        .await?;
        if daemon.executions().own_agents().await?.has(&side.id) {
            let about = About::space(&side.name, &side.id);
            let message = format!("Space {} ({}): {conflict}", side.number, side.name);
            let alert = NewAlert::shoal(AlertKind::BranchesConflict, about, message);
            (daemon.coordination())
                .tell_coordinator(daemon.coordination_daemon(), alert, false, Source::Daemon)
                .await;
        }
        Ok(())
    }
}

/// What conflicts with `other`, naming it, its branch, its PR and the first
/// paths of each kind `found` holds.
fn conflict(other: &Side, found: &Found) -> String {
    let workspace = &other.workspace;
    let unfinished = &workspace.branch;
    let pr = (unfinished.pr.as_ref()).map_or_else(String::new, |pr| format!(", PR {pr}"));
    let mut text = format!(
        "Conflicts with space {} ({}), branch {}{pr}",
        workspace.number, workspace.name, unfinished.branch
    );
    if !found.files.is_empty() {
        text.push_str(&format!(": {}", listed(&found.files)));
    }
    if !found.changed_on_both_sides.is_empty() {
        let changed = listed(&found.changed_on_both_sides);
        text.push_str(&format!("; changed on both sides: {changed}"));
    }
    text
}

/// What the pair's younger side does: stack on the older one, or stop
/// until it merges. A side started at the same time as the other counts as
/// the younger, so each of two such sides hears what to do.
fn suggestion(pair: &Pair<'_>) -> String {
    let (side, other) = (&pair.side.workspace, &pair.other.workspace);
    let number = other.number;
    if side.branch.started_at < other.branch.started_at {
        return format!(
            "Space {number} started later, so its agent stacks it on this workspace or stops until this one merges"
        );
    }
    let onto = match pair.other.here {
        true => other.branch.branch.to_string(),
        false => format!("origin/{}", other.branch.branch),
    };
    format!(
        "This workspace started later: stack it on space {number} with `shoal branch base set {number}` and rebase onto {onto}, or stop until space {number} merges"
    )
}

/// The first of `files`, and how many more there are.
fn listed(files: &[String]) -> String {
    let mut listed = files[..files.len().min(MAX_LISTED_FILES)].join(", ");
    if files.len() > MAX_LISTED_FILES {
        listed.push_str(&format!(" and {} more", files.len() - MAX_LISTED_FILES));
    }
    listed
}
