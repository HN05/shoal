//! Each space's progress: its status line, plan steps and blockers. See
//! `docs/design/progress.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::among::Among;
use shoal_store::{State, Write};
use std::collections::HashSet;

use super::notifications::AlertKind;
use crate::follow_ups::{FollowUp, FollowUps, Notice};
use crate::time::UnixTime;
use shoal_protocol::progress;
use shoal_protocol::{
    events::{BlockerEvent, EventKind},
    progress::{
        MAX_STEPS, PlanStep, Progress, ProgressChange, RecordedBlocker, StepNumber, StepState,
    },
    space_names::SpaceSelector,
};

pub mod blocker_sections;
pub mod blockers;
mod clearing;
pub mod dependencies;
pub mod issue_blockers;
mod naming;
pub mod publish;
mod recording;
pub(crate) mod rows;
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
    /// The progress record keeps them, each beside its step.
    #[serde(skip)]
    pub blockers: Vec<blockers::Stored>,
}

enum Change {
    Plan(ProgressChange),
    AddBlocker {
        blocker: RecordedBlocker,
        item: Option<shoal_forge_types::items::reference::ItemRef>,
        step: Option<StepNumber>,
    },
    RemoveBlocker {
        named: blockers::Named,
        step: Option<StepNumber>,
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
        let state = |wanted: fn(StepState) -> bool| {
            StepNumber::numbered(&self.steps)
                .find_map(|(number, step)| wanted(step.state).then_some(number))
        };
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
pub fn current(state: &State, id: &SpaceId) -> Option<Progress> {
    stored(state, id).and_then(shown)
}

/// Each space's [`current`] progress, of every space that shows one.
pub fn of_every_space(state: &State) -> Vec<(SpaceId, Progress)> {
    (rows::every(state).into_iter())
        .filter_map(|(space, plan)| Some((space, shown(plan)?)))
        .collect()
}

/// The spaces `among` covers whose [`current`] progress is blocked.
pub fn blocked_among(state: &State, among: &Among) -> HashSet<SpaceId> {
    let plans = rows::stored_among(state, among).into_iter();
    plans
        .filter_map(|(space, plan)| shown(plan)?.blocked().then_some(space))
        .collect()
}

/// The progress `plan` shows, none for an empty one.
fn shown((plan, updated_at): (Plan, UnixTime)) -> Option<Progress> {
    (!plan.is_empty()).then(|| plan.progress(updated_at))
}

/// Records nothing when the plan changed after the PRs were written.
fn mark_published(tx: &Write<'_>, id: &SpaceId, plan: &Plan) -> Result<()> {
    if stored(&tx.state(), id).is_some_and(|(stored, _)| stored == *plan) {
        rows::mark_published(tx, id);
    }
    Ok(())
}

/// Runs in the caller's transaction and journals the change. Returns what
/// follows it, with the forge work its blockers' dependencies take.
fn save(tx: &Write<'_>, id: &SpaceId, change: Change, now: UnixTime) -> Result<FollowUps> {
    let before = stored(&tx.state(), id)
        .map(|(plan, _)| plan)
        .unwrap_or_default();
    let (after, events) = before.clone().applied(change)?;
    let (after, dependencies) = settle(tx, id, &before, after)?;
    let (_, written) = write(tx, id, &before, after, &events, now)?;
    Ok(written.and(dependencies))
}

/// Runs in the caller's transaction, before the plan `after` replaces
/// `before`: settles which blocker owns each dependency Shoal wrote,
/// queues the removal of those the plan no longer ties, and returns the
/// forge work that follows.
fn settle(tx: &Write<'_>, id: &SpaceId, before: &Plan, after: Plan) -> Result<(Plan, FollowUps)> {
    let queued = dependencies::queued_removals(&tx.state());
    let (after, settled) = after.settled(before, &queued);
    dependencies::forget_removals(tx, &settled.kept);
    let removals = settled.removals;
    dependencies::queue_removals(tx, &removals);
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
/// blocker `events`. Returns whether it changed anything, with what
/// follows: the progress's publication in the space's draft PRs, and a
/// notice once the space became blocked.
fn write(
    tx: &Write<'_>,
    id: &SpaceId,
    before: &Plan,
    after: Plan,
    events: &[(EventKind, BlockerEvent)],
    now: UnixTime,
) -> Result<(bool, FollowUps)> {
    if after == *before {
        return Ok((false, FollowUps::default()));
    }
    for (kind, event) in events {
        super::events::record_blocker(tx, id, *kind, event)?;
    }
    let sections = blocker_sections::changed_items(&before.blockers, &after.blockers);
    blocker_sections::queue(tx, &sections);
    rows::write(tx, id, &after, now);
    let progress = after.progress(now);
    super::events::record_progress(tx, id, &progress)?;
    let published = FollowUps::call(FollowUp::PublishProgress(id.clone()));
    let became_blocked = progress.blocked() && !before.progress(now).blocked();
    let notice = match became_blocked {
        true => blocked_notice(tx, id, &progress)?,
        false => None,
    };
    Ok((true, notice.into_iter().fold(published, FollowUps::then)))
}

/// Tells the space's coordinator, or the user without one, what blocks the
/// space.
fn blocked_notice(tx: &Write<'_>, id: &SpaceId, progress: &Progress) -> Result<Option<FollowUp>> {
    let Some(name) = shoal_store::space_records::name_of(tx, id)? else {
        return Ok(None);
    };
    let blockers: Vec<String> = (progress.all_blockers())
        .map(|(_, blocker)| format!("{}: {}", blocker.cause(), blocker.reason))
        .collect();
    let message = format!(
        "Space {} ({name}) is blocked by {}",
        shoal_store::spaces::shown(tx, id)?,
        blockers.join("; ")
    );
    Ok(Some(FollowUp::Notify(Notice {
        name,
        id: id.clone(),
        kind: AlertKind::SpaceBlocked,
        message,
    })))
}

/// Runs in the caller's transaction, as a completion's summary does.
/// Returns whether the line changed, with what follows.
pub fn record_status(
    tx: &Write<'_>,
    id: &SpaceId,
    status: Option<&str>,
    now: UnixTime,
) -> Result<(bool, FollowUps)> {
    let Some(status) = status else {
        return Ok((false, FollowUps::default()));
    };
    // A status line leaves the blockers, and so their dependencies, alone.
    let before = stored(&tx.state(), id)
        .map(|(plan, _)| plan)
        .unwrap_or_default();
    let after = (before.clone()).changed(ProgressChange::Status(Some(status.to_owned())));
    write(tx, id, &before, after, &[], now)
}

fn blocked(progress: Option<&Progress>) -> bool {
    progress.is_some_and(Progress::blocked)
}

/// Runs in the caller's transaction, as completion does, and journals each
/// removal. Returns whether any blocker went, with what follows and the
/// forge work its dependencies take.
pub fn remove_blockers(tx: &Write<'_>, id: &SpaceId, now: UnixTime) -> Result<(bool, FollowUps)> {
    let Some((before, _)) = stored(&tx.state(), id) else {
        return Ok((false, FollowUps::default()));
    };
    let (after, removed) = before.clone().unblocked();
    let events: Vec<_> = (removed.iter())
        .map(|stored| (EventKind::BlockerRemoved, before.event(stored, None)))
        .collect();
    let (after, dependencies) = settle(tx, id, &before, after)?;
    let (changed, written) = write(tx, id, &before, after, &events, now)?;
    Ok((changed, written.and(dependencies)))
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
        let follow_ups = (self.store)
            .write(move |db| save(db, &query, change, now))
            .await?;
        // The answer shows where a new blocker's dependency ended up.
        self.follow_up(daemon, follow_ups).await?;
        Ok(current(&self.store.state(), &id))
    }

    pub async fn space_blocked(&self, id: &SpaceId) -> Result<bool> {
        Ok(blocked(current(&self.store.state(), id).as_ref()))
    }

    pub async fn space_progress(&self, selector: &SpaceSelector) -> Result<Option<Progress>> {
        let space = self.space(selector).await?;
        Ok(current(&self.store.state(), &space.id))
    }
}

#[cfg(test)]
mod tests;
