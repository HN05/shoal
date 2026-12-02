//! Each space's progress: its status line, plan steps and blockers. See
//! `docs/design/progress.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::among::Among;
use std::collections::HashSet;

use super::notifications::AlertKind;
use crate::follow_ups::{FollowUp, FollowUps};
use crate::model::Space;
use crate::time::UnixTime;
use shoal_protocol::progress;
use shoal_protocol::{
    events::{BlockerEvent, EventKind},
    progress::{MAX_STEPS, PlanStep, Progress, ProgressChange, RecordedBlocker, StepState},
    space_names::SpaceSelector,
};

pub mod blocker_sections;
pub mod blockers;
mod clearing;
pub mod dependencies;
mod naming;
pub mod publish;
mod recording;
mod rows;
pub mod section;

pub use clearing::Cleared;
pub use publish::{Publications, run};
use rows::stored;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Plan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<PlanStep>,
    /// Kept in rows of their own, which queries read.
    #[serde(skip)]
    pub blockers: Vec<blockers::Stored>,
}

enum Change {
    Plan(ProgressChange),
    AddBlocker {
        blocker: RecordedBlocker,
        item: Option<shoal_forge_types::items::reference::ItemRef>,
        step: Option<usize>,
    },
    RemoveBlocker {
        named: blockers::Named,
        step: Option<usize>,
    },
}

impl Plan {
    /// Keeps the first [`MAX_STEPS`] steps and the blockers of the steps it
    /// keeps. Also returns the blocker events to journal.
    fn applied(self, change: Change) -> Result<(Self, Vec<(EventKind, BlockerEvent)>)> {
        Ok(match change {
            Change::Plan(change) => (self.changed(change), Vec::new()),
            Change::AddBlocker {
                blocker,
                item,
                step,
            } => {
                let (plan, added) = self.with_blocker(blocker, item, step)?;
                let event = plan.event(&added, None);
                (plan, vec![(EventKind::BlockerAdded, event)])
            }
            Change::RemoveBlocker { named, step } => {
                let (plan, removed) = self.without_blocker(&named, step)?;
                let event = plan.event(&removed, None);
                (plan, vec![(EventKind::BlockerRemoved, event)])
            }
        })
    }

    /// Keeps the first [`MAX_STEPS`] steps. Blocker changes need their
    /// blockers looked up, so only [`Self::applied`] takes them.
    pub fn changed(mut self, change: ProgressChange) -> Self {
        match change {
            ProgressChange::Status(status) => self.status = status,
            ProgressChange::Steps(steps) => self.steps = steps,
            ProgressChange::StepCreated(step) => self.create(step),
            ProgressChange::StepChanged {
                key,
                name,
                state,
                removed,
            } => self.change(&key, name, state, removed),
            ProgressChange::AddBlocker { .. } | ProgressChange::RemoveBlocker { .. } => {}
        }
        self.steps.truncate(MAX_STEPS);
        self.prune_blockers();
        self
    }

    /// A key the plan already has starts a new plan, without the old plan's
    /// step blockers.
    fn create(&mut self, step: PlanStep) {
        let known = |known: &PlanStep| step.key.is_some() && known.key == step.key;
        if self.steps.iter().any(known) {
            self.steps.clear();
            // The new plan's steps reuse the old keys for other work.
            self.drop_step_blockers();
        }
        self.steps.push(step);
    }

    /// A key the plan lacks changes nothing.
    fn change(&mut self, key: &str, name: Option<String>, state: Option<StepState>, removed: bool) {
        let Some(at) = (self.steps.iter()).position(|step| step.key.as_deref() == Some(key)) else {
            return;
        };
        if removed {
            self.steps.remove(at);
            return;
        }
        let step = &mut self.steps[at];
        if let Some(name) = name {
            step.name = name;
        }
        if let Some(state) = state {
            step.state = state;
        }
    }

    fn is_empty(&self) -> bool {
        self.status.is_none() && self.steps.is_empty() && self.blockers.is_empty()
    }

    pub fn progress(&self, updated_at: UnixTime) -> Progress {
        let state =
            |wanted: fn(StepState) -> bool| (self.steps.iter()).position(|step| wanted(step.state));
        let current = state(|state| state == StepState::Active)
            .or_else(|| state(|state| state != StepState::Done));
        Progress {
            status: self.status.clone(),
            steps: (self.steps.iter())
                .map(|step| blockers::step(self, step, step.state == StepState::Done))
                .collect(),
            current,
            blockers: self.space_blockers(),
            updated_at,
        }
    }
}

/// None before the agent reported any, and once it cleared all of it.
pub fn current(db: &Connection, id: &SpaceId) -> Result<Option<Progress>> {
    Ok(stored(db, id)?.and_then(shown))
}

/// The spaces `among` covers whose [`current`] progress is blocked.
pub fn blocked_among(db: &Connection, among: &Among) -> Result<HashSet<SpaceId>> {
    let plans = rows::stored_among(db, among)?.into_iter();
    Ok(plans
        .filter_map(|(space, plan)| shown(plan)?.blocked().then_some(space))
        .collect())
}

/// The progress `plan` shows, none for an empty one.
fn shown((plan, updated_at): (Plan, UnixTime)) -> Option<Progress> {
    (!plan.is_empty()).then(|| plan.progress(updated_at))
}

/// Records nothing when the plan changed after the PRs were written.
fn mark_published(tx: &Write<'_>, id: &SpaceId, plan: &Plan) -> Result<()> {
    if stored(tx, id)?.is_some_and(|(stored, _)| stored == *plan) {
        rows::mark_published(tx, id)?;
    }
    Ok(())
}

/// Runs in the caller's transaction and journals the change. Returns
/// whether it changed anything, with the forge work its blockers'
/// dependencies take.
fn save(tx: &Write<'_>, id: &SpaceId, change: Change, now: UnixTime) -> Result<(bool, FollowUps)> {
    let before = stored(tx, id)?.map(|(plan, _)| plan).unwrap_or_default();
    let (after, events) = before.clone().applied(change)?;
    let (after, follow_ups) = settle(tx, id, &before, after)?;
    Ok((
        write(tx, id, &before, after, &events, now)?.is_some(),
        follow_ups,
    ))
}

/// Runs in the caller's transaction, before the plan `after` replaces
/// `before`: settles which blocker owns each dependency Shoal wrote,
/// queues the removal of those the plan no longer ties, and returns the
/// forge work that follows.
fn settle(tx: &Write<'_>, id: &SpaceId, before: &Plan, after: Plan) -> Result<(Plan, FollowUps)> {
    let queued = dependencies::queued_removals(tx)?;
    let (after, settled) = after.settled(before, &queued);
    dependencies::forget_removals(tx, &settled.kept)?;
    let removals = settled.removals;
    dependencies::queue_removals(tx, &removals)?;
    let mut follow_ups = FollowUps::default();
    if settled.writes {
        follow_ups = follow_ups.then(FollowUp::WriteDependencies(id.clone()));
    }
    if !removals.is_empty() || settled.released || !settled.abandoned.is_empty() {
        follow_ups = follow_ups.then(FollowUp::RemoveDependencies);
    }
    Ok((after, follow_ups))
}

/// Runs in the caller's transaction and journals the change with the
/// blocker `events`. `None` when it changes nothing.
fn write(
    tx: &Write<'_>,
    id: &SpaceId,
    before: &Plan,
    after: Plan,
    events: &[(EventKind, BlockerEvent)],
    now: UnixTime,
) -> Result<Option<Progress>> {
    if after == *before {
        return Ok(None);
    }
    for (kind, event) in events {
        super::events::record_blocker(tx, id, *kind, event)?;
    }
    let sections = blocker_sections::changed_items(&before.blockers, &after.blockers);
    blocker_sections::queue(tx, &sections)?;
    rows::write(tx, id, &after, now)?;
    let progress = after.progress(now);
    super::events::record_progress(tx, id, &progress)?;
    Ok(Some(progress))
}

/// Runs in the caller's transaction, as a completion's summary does.
/// Returns whether the line changed.
pub fn record_status(
    tx: &Write<'_>,
    id: &SpaceId,
    status: Option<&str>,
    now: UnixTime,
) -> Result<bool> {
    let Some(status) = status else {
        return Ok(false);
    };
    // A status line leaves the blockers, and so their dependencies, alone.
    let before = stored(tx, id)?.map(|(plan, _)| plan).unwrap_or_default();
    let after = (before.clone()).changed(ProgressChange::Status(Some(status.to_owned())));
    Ok(write(tx, id, &before, after, &[], now)?.is_some())
}

fn blocked(progress: Option<&Progress>) -> bool {
    progress.is_some_and(Progress::blocked)
}

/// Runs in the caller's transaction, as completion does, and journals each
/// removal. Returns whether any blocker went, with the forge work its
/// dependencies take.
pub fn remove_blockers(tx: &Write<'_>, id: &SpaceId, now: UnixTime) -> Result<(bool, FollowUps)> {
    let Some((before, _)) = stored(tx, id)? else {
        return Ok((false, FollowUps::default()));
    };
    let (after, removed) = before.clone().unblocked();
    let events: Vec<_> = (removed.iter())
        .map(|stored| (EventKind::BlockerRemoved, before.event(stored, None)))
        .collect();
    let (after, mut follow_ups) = settle(tx, id, &before, after)?;
    let changed = write(tx, id, &before, after, &events, now)?.is_some();
    if changed {
        follow_ups = follow_ups.then(FollowUp::PublishSections);
    }
    Ok((changed, follow_ups))
}

fn validate(change: &ProgressChange) -> Result<()> {
    match change {
        ProgressChange::Status(status) => status.as_deref().map_or(Ok(()), |status| {
            progress::validate_line("status lines", status)
        }),
        ProgressChange::Steps(steps) => steps.iter().try_for_each(validate_step),
        ProgressChange::StepCreated(step) => validate_step(step),
        ProgressChange::StepChanged { key, name, .. } => {
            validate_key(key)?;
            name.as_deref()
                .map_or(Ok(()), |name| progress::validate_line("step names", name))
        }
        ProgressChange::AddBlocker { reason, .. } => {
            progress::validate_line("blocker reasons", reason)
        }
        ProgressChange::RemoveBlocker { .. } => Ok(()),
    }
}

fn validate_step(step: &PlanStep) -> Result<()> {
    progress::validate_line("step names", &step.name)?;
    step.key.as_deref().map_or(Ok(()), validate_key)
}

fn validate_key(key: &str) -> Result<()> {
    ensure!(
        !key.is_empty()
            && key.len() <= crate::validate::MAX_NAME_LEN
            && !key.chars().any(char::is_control),
        "step keys must be 1–{} bytes without control characters",
        crate::validate::MAX_NAME_LEN
    );
    Ok(())
}

impl Spaces {
    pub async fn set_progress(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        change: ProgressChange,
    ) -> Result<Option<Progress>> {
        validate(&change)?;
        let space = self.space(selector).await?;
        let change = self.looked_up(daemon, &space, change).await?;
        let id = space.id.to_owned();
        let now = UnixTime::now();
        let query = id.clone();
        let (was_blocked, changed, follow_ups) = (self.store)
            .write(move |db| {
                let was_blocked = blocked(current(db, &query)?.as_ref());
                let (changed, follow_ups) = save(db, &query, change, now)?;
                Ok((was_blocked, changed, follow_ups))
            })
            .await?;
        if changed {
            self.publications.request(&id);
        }
        // The answer shows where a new blocker's dependency ended up.
        self.follow_up(daemon, follow_ups).await?;
        let query = id.clone();
        let progress = self.store.read(move |db| current(db, &query)).await?;
        if let Some(progress) = progress.as_ref().filter(|_| !was_blocked) {
            self.notify_blocked(daemon, &space, progress).await;
        }
        Ok(progress)
    }

    /// Tells the space's coordinator, or the user without one. A step
    /// blocker while other work remains tells no one.
    async fn notify_blocked(&self, daemon: &dyn Daemon, space: &Space, progress: &Progress) {
        if !progress.blocked() {
            return;
        }
        let blockers: Vec<String> = (progress.all_blockers())
            .map(|(_, blocker)| format!("{}: {}", blocker.cause(), blocker.reason))
            .collect();
        let message = format!(
            "Space {} ({}) is blocked by {}",
            space.number,
            space.name,
            blockers.join("; ")
        );
        let kind = AlertKind::SpaceBlocked;
        (daemon.coordination().notify_space(
            daemon.coordination_daemon(),
            &space.name,
            &space.id,
            kind,
            message,
        ))
        .await;
    }

    pub async fn space_blocked(&self, id: &SpaceId) -> Result<bool> {
        let id = id.to_owned();
        let progress = self.store.read(move |db| current(db, &id)).await?;
        Ok(blocked(progress.as_ref()))
    }

    pub async fn space_progress(&self, selector: &SpaceSelector) -> Result<Option<Progress>> {
        let id = self.space(selector).await?.id.to_owned();
        self.store.read(move |db| current(db, &id)).await
    }
}

#[cfg(test)]
mod tests;
