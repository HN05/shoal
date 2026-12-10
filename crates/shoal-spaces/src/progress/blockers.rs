//! What blocks a space or a step of its plan. A step's blocker follows the
//! step by the key its plan tool gave it, or by name without one, and goes
//! with the step. [`super::replanning`] says how it follows a renamed step.
use anyhow::{Context as _, Result, bail};

use super::Plan;
use crate::blockers::{Lookup, Lookups, Target};
use crate::state::BlockerKind;
use shoal_protocol::{
    events::BlockerEvent,
    progress::{PlanStep, RecordedBlocker, Step, StepNumber},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub blocker: RecordedBlocker,
    pub step: Option<StepRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepRef {
    Key(String),
    Name(String),
}

impl StepRef {
    fn of(step: &PlanStep) -> Self {
        match &step.key {
            Some(key) => Self::Key(key.clone()),
            None => Self::Name(step.name.clone()),
        }
    }

    pub(super) fn names(&self, step: &PlanStep) -> bool {
        *self == Self::of(step)
    }
}

/// The blockers a removal names: those of `kind` whose target, a space's ID
/// or an item's URL, is one of `names`.
pub struct Named {
    pub kind: BlockerKind,
    pub names: Vec<String>,
}

impl Named {
    fn matches(&self, blocker: &RecordedBlocker) -> bool {
        let kind = |kind| matches!(kind, BlockerKind::Space | BlockerKind::Launch);
        (blocker.kind == self.kind || (kind(blocker.kind) && kind(self.kind)))
            && self.names.contains(&blocker.target)
    }
}

impl Plan {
    /// None for `step` puts the blocker on the space. Replaces the reason of
    /// the same blocker there.
    pub fn with_blocker(
        mut self,
        blocker: RecordedBlocker,
        step: Option<StepNumber>,
    ) -> Result<(Self, Stored)> {
        let step = self.step_ref(step)?;
        let same = |stored: &Stored| {
            stored.step == step
                && stored.blocker.kind == blocker.kind
                && stored.blocker.target == blocker.target
        };
        self.blockers.retain(|stored| !same(stored));
        let added = Stored { blocker, step };
        self.blockers.push(added.clone());
        Ok((self, added))
    }

    /// None for `step` takes the blocker off the space.
    pub fn without_blocker(
        mut self,
        named: &Named,
        step: Option<StepNumber>,
    ) -> Result<(Self, Stored)> {
        let step = self.step_ref(step)?;
        let at = (self.blockers.iter())
            .position(|stored| stored.step == step && named.matches(&stored.blocker))
            .context("no such blocker; shoal progress lists them")?;
        let removed = self.blockers.remove(at);
        Ok((self, removed))
    }

    pub(super) fn unblocked(mut self) -> (Self, Vec<Stored>) {
        let removed = std::mem::take(&mut self.blockers);
        (self, removed)
    }

    /// Keeps the space's own blockers. Returns those it dropped.
    pub(super) fn drop_step_blockers(&mut self) -> Vec<Stored> {
        dropped(&mut self.blockers, |stored| stored.step.is_none())
    }

    /// Drops the blockers of steps the plan no longer has, and returns them.
    pub(super) fn prune_blockers(&mut self) -> Vec<Stored> {
        let steps = &self.steps;
        dropped(&mut self.blockers, |stored| {
            (stored.step.as_ref()).is_none_or(|step| steps.iter().any(|known| step.names(known)))
        })
    }

    /// Moves the blockers of each step `renames` names, by its name, to
    /// that step's new name. Returns the blockers it moved, each with its
    /// step's old name.
    pub(super) fn follow_renames(&mut self, renames: &[(String, String)]) -> Vec<(Stored, String)> {
        let mut moved = Vec::new();
        for stored in &mut self.blockers {
            let Some(StepRef::Name(name)) = &stored.step else {
                continue;
            };
            let Some((from, to)) = renames.iter().find(|(from, _)| from == name) else {
                continue;
            };
            stored.step = Some(StepRef::Name(to.clone()));
            moved.push((stored.clone(), from.clone()));
        }
        moved
    }

    /// Clears the blockers `found` says cleared, and records each failed
    /// lookup on its blocker. Also returns the journal records of the
    /// blockers it removed.
    pub(super) fn cleared(mut self, found: &Lookups) -> (Self, Vec<BlockerEvent>) {
        let mut cleared = Vec::new();
        let mut kept = Vec::new();
        for mut stored in std::mem::take(&mut self.blockers) {
            let target = (stored.blocker.kind, stored.blocker.target.clone());
            match found.get(&target) {
                Some(Lookup::Cleared(how)) => {
                    cleared.push((stored, how.clone()));
                    continue;
                }
                Some(Lookup::Failed(error)) => stored.blocker.lookup_failed = Some(error.clone()),
                Some(Lookup::Open) => stored.blocker.lookup_failed = None,
                None => {}
            }
            kept.push(stored);
        }
        self.blockers = kept;
        let events = (cleared.into_iter())
            .map(|(stored, how)| self.event(&stored, Some(how)))
            .collect();
        (self, events)
    }

    pub(super) fn targets(&self) -> impl Iterator<Item = Target> + '_ {
        (self.blockers.iter()).map(|stored| (stored.blocker.kind, stored.blocker.target.clone()))
    }

    /// None for `step` names the space.
    fn step_ref(&self, step: Option<StepNumber>) -> Result<Option<StepRef>> {
        let Some(number) = step else {
            return Ok(None);
        };
        match number.of(&self.steps) {
            Some(step) => Ok(Some(StepRef::of(step))),
            None => bail!("the plan has no step {number}; shoal progress lists them"),
        }
    }

    pub fn space_blockers(&self) -> Vec<RecordedBlocker> {
        (self.blockers.iter())
            .filter(|stored| stored.step.is_none())
            .map(|stored| stored.blocker.clone())
            .collect()
    }

    pub(super) fn step_blockers(&self, step: &PlanStep) -> Vec<RecordedBlocker> {
        (self.blockers.iter())
            .filter(|stored| stored.step.as_ref().is_some_and(|known| known.names(step)))
            .map(|stored| stored.blocker.clone())
            .collect()
    }

    pub(super) fn event(&self, stored: &Stored, cleared: Option<String>) -> BlockerEvent {
        let step = (stored.step.as_ref())
            .and_then(|step| self.steps.iter().find(|known| step.names(known)))
            .map(|step| step.name.clone());
        BlockerEvent {
            blocker: stored.blocker.clone(),
            step,
            cleared,
        }
    }
}

/// Keeps the `blockers` that `keep` keeps, and returns the others.
fn dropped(blockers: &mut Vec<Stored>, keep: impl Fn(&Stored) -> bool) -> Vec<Stored> {
    let (kept, dropped) = (std::mem::take(blockers).into_iter()).partition(|stored| keep(stored));
    *blockers = kept;
    dropped
}

pub(super) fn step(plan: &Plan, step: &PlanStep, done: bool) -> Step {
    Step {
        name: step.name.clone(),
        done,
        blockers: plan.step_blockers(step),
    }
}

#[cfg(test)]
mod tests;
