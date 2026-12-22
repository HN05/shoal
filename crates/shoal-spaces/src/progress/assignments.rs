use std::collections::HashSet;

use anyhow::Result;
use shoal_daemon_base::blockers::{Lookup, Lookups};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::AlertKind,
    progress::{IssueWaits as Waits, RecordedBlocker},
    time::UnixTime,
};
use shoal_store::{State, Write};

use super::{Plan, rows, stored, tell_of_block, write};
use crate::{alerting::Alerting, follow_ups::FollowUps};
use shoal_daemon_base::alerts::{About, NewAlert};

pub fn held_spaces(state: &State) -> HashSet<SpaceId> {
    rows::every(state)
        .into_iter()
        .filter(|(_, (plan, _))| !plan.issue_waits.is_empty())
        .map(|(space, _)| space)
        .collect()
}

pub(super) fn blockers(waits: &Waits) -> impl Iterator<Item = RecordedBlocker> + '_ {
    waits.iter().flat_map(|(issue, targets)| {
        targets.iter().map(move |(kind, url)| RecordedBlocker {
            kind: *kind,
            target: url.clone(),
            name: url.clone(),
            reason: format!("blocks assigned issue {issue}"),
            lookup_failed: None,
        })
    })
}

pub fn effective(state: &State, id: &SpaceId, waits: Waits) -> Waits {
    match stored(state, id) {
        Some((plan, _)) => plan.effective_waits(waits),
        None => waits,
    }
}

impl Plan {
    pub(super) fn effective_waits(&self, mut waits: Waits) -> Waits {
        for targets in waits.values_mut() {
            targets.retain(|(_, url)| !self.ignored_dependencies.contains(url));
            if targets.is_empty() {
                return Waits::new();
            }
        }
        waits
    }
}

pub fn still_waiting(mut issues: Waits, found: &Lookups, previous: &Waits) -> Waits {
    for (issue, targets) in &mut issues {
        targets.retain(|target| match found.get(target) {
            Some(Lookup::Open) => true,
            Some(Lookup::Cleared(_)) => false,
            Some(Lookup::Failed(_)) | None => {
                previous.get(issue).is_some_and(|old| old.contains(target))
            }
        });
        if targets.is_empty() {
            return Waits::new();
        }
    }
    issues
}

fn change_message(before: &Plan, after: &Plan) -> String {
    if after.issue_waits.is_empty() {
        let issues = before
            .issue_waits
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let mut message = format!("Issue dependencies no longer hold your work on {issues}.");
        if after.progress(UnixTime::EPOCH).blocked() {
            message.push_str(" Your space still has local blockers. Check `shoal progress`.");
        }
        return message;
    }
    let mut message = String::from(
        "Every assigned issue is blocked. Shoal will pause your work after this turn.",
    );
    for blocker in blockers(&after.issue_waits) {
        message.push_str(&format!("\n- {} {}", blocker.name, blocker.reason));
    }
    message
        .push_str("\nShoal resumes your work when an issue is free and local blockers allow it.");
    message
}

pub fn record(
    tx: &Write<'_>,
    alerting: &Alerting,
    id: &SpaceId,
    waits: Waits,
    now: UnixTime,
) -> Result<FollowUps> {
    let before = stored(&tx.state(), id)
        .map(|(plan, _)| plan)
        .unwrap_or_default();
    if before.issue_waits == waits || crate::spaces::done::is_done(&tx.state(), id) {
        return Ok(FollowUps::default());
    }
    let after = Plan {
        issue_waits: waits,
        ..before.clone()
    };
    let kind = AlertKind::BlockersChanged;
    let alert = NewAlert::shoal(kind, About::default(), change_message(&before, &after));
    let (was_blocked, progress) = (before.progress(now).blocked(), after.progress(now));
    let (_, written) = write(tx, id, &before, after, &[], now)?;
    let blocked = tell_of_block(tx, alerting, id, was_blocked, &progress)?;
    Ok(written
        .and(blocked)
        .and(alerting.tell_agent(tx, id, &alert)?))
}

pub fn current(state: &State, id: &SpaceId) -> Waits {
    stored(state, id)
        .map(|(plan, _)| plan.issue_waits)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
