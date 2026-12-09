//! What the check tells of a pair that conflicts, and whom.
use anyhow::Result;
use shoal_daemon_base::{
    alerts::{About, AlertKind, NewAlert},
    notifications::Source,
};
use shoal_selectors::Selector;

use super::{
    Found,
    sides::{Pair, Side, Unfinished},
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
            let message = format!(
                "Space {} ({}): {conflict}",
                Selector::from(side.number),
                side.name
            );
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
        Selector::from(workspace.number),
        workspace.name,
        unfinished.branch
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
/// until it merges. Only a workspace here records its base, so a side whose
/// other side runs elsewhere rebases onto its pushed branch instead.
fn suggestion(pair: &Pair<'_>) -> String {
    let (side, other) = (&pair.side.workspace, &pair.other.workspace);
    let number = other.number;
    if !younger(side, other) {
        return format!(
            "Space {number} started later, so its agent stacks it on this workspace or stops until this one merges",
            number = Selector::from(number)
        );
    }
    let branch = &other.branch.branch;
    match pair.other.here {
        true => format!(
            "This workspace started later: stack it on space {number} with `shoal branch base set {number}` and rebase onto {branch}, or stop until space {number} merges",
            number = Selector::from(number)
        ),
        false => format!(
            "This workspace started later: rebase it onto origin/{branch} to build on space {number}, which runs on another machine, or stop until space {number} merges",
            number = Selector::from(number)
        ),
    }
}

/// Whether `side` started after `other`. Of two started in the same second,
/// the one with the greater ID counts as younger, so exactly one of them
/// stacks or waits.
fn younger(side: &Unfinished, other: &Unfinished) -> bool {
    (side.branch.started_at, &side.id) > (other.branch.started_at, &other.id)
}

/// The first of `files`, and how many more there are.
fn listed(files: &[String]) -> String {
    let mut listed = files[..files.len().min(MAX_LISTED_FILES)].join(", ");
    if files.len() > MAX_LISTED_FILES {
        listed.push_str(&format!(" and {} more", files.len() - MAX_LISTED_FILES));
    }
    listed
}
