//! What blocks a space or a step of its plan. A step's blocker follows the
//! step by the key its plan tool gave it, or by name without one, and goes
//! with the step.
use anyhow::{Context as _, Result, bail};

use std::collections::BTreeSet;

use super::Plan;
use super::blocker_sections::DeletedLines;
use super::dependencies::Pair;
use crate::blockers::{Lookup, Lookups, Target};
use crate::state::BlockerKind;
use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::{
    events::BlockerEvent,
    progress::{PlanStep, RecordedBlocker, Recording, Step, StepNumber},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub blocker: RecordedBlocker,
    pub step: Option<StepRef>,
    /// The issue or PR the blocker names, read where the blocker was, so
    /// the decisions over it read no forge's routes.
    pub item: Option<ItemRef>,
}

impl Stored {
    /// Whether a dependency or line of `issue` records the blocker, which
    /// names `blocker`.
    pub(super) fn records(&self, issue: &ItemRef, blocker: &ItemRef) -> bool {
        let on = match &self.blocker.recorded {
            Some(Recording::Dependency { issue, .. } | Recording::Section { issue, .. }) => issue,
            Some(Recording::ShoalOnly { .. }) | None => return false,
        };
        let names = self.item.as_ref().map(ItemRef::identity);
        on.identity() == issue.identity() && names == Some(blocker.identity())
    }

    /// The issue or PR `blocker` names, as reading it finds it now.
    pub fn item_of(blocker: &RecordedBlocker) -> Option<ItemRef> {
        let names_item = matches!(blocker.kind, BlockerKind::Issue | BlockerKind::Pr);
        names_item.then(|| blocker.target.parse().ok()).flatten()
    }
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

    fn names(&self, step: &PlanStep) -> bool {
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
        item: Option<ItemRef>,
        step: Option<StepNumber>,
    ) -> Result<(Self, Stored)> {
        let step = self.step_ref(step)?;
        let same = |stored: &Stored| {
            stored.step == step
                && stored.blocker.kind == blocker.kind
                && stored.blocker.target == blocker.target
        };
        self.blockers.retain(|stored| !same(stored));
        let added = Stored {
            blocker,
            step,
            item,
        };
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

    /// Keeps the space's own blockers.
    pub(super) fn drop_step_blockers(&mut self) {
        self.blockers.retain(|stored| stored.step.is_none());
    }

    pub(super) fn prune_blockers(&mut self) {
        let steps = &self.steps;
        self.blockers.retain(|stored| {
            (stored.step.as_ref()).is_none_or(|step| steps.iter().any(|known| step.names(known)))
        });
    }

    /// Clears the blockers `found` says cleared, those whose dependency
    /// Shoal tied is among `removed` from the forge, and those whose line
    /// of a "Blocked by" section is among `deleted`. Records each failed
    /// lookup on its blocker. Also returns the journal records of the
    /// blockers it removed.
    pub(super) fn cleared(
        mut self,
        found: &Lookups,
        (removed, deleted): (&BTreeSet<Pair>, &DeletedLines),
    ) -> (Self, Vec<BlockerEvent>) {
        let mut cleared = Vec::new();
        let mut kept = Vec::new();
        for mut stored in std::mem::take(&mut self.blockers) {
            let lifted = stored
                .lifted(removed)
                .or_else(|| stored.deleted_line(deleted));
            if let Some(how) = lifted {
                cleared.push((stored, how));
                continue;
            }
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

    /// Takes off the blockers that the dependency or line of `blocker` on
    /// `issue` records, which someone removed. Also returns the journal
    /// records of those it took off.
    pub(super) fn lifted_from(
        mut self,
        issue: &ItemRef,
        blocker: &ItemRef,
    ) -> (Self, Vec<BlockerEvent>) {
        let (lifted, kept) = (std::mem::take(&mut self.blockers).into_iter())
            .partition::<Vec<_>, _>(|stored| stored.records(issue, blocker));
        self.blockers = kept;
        let how = format!(
            "lifted: its blocker was removed from #{}",
            issue.number().get()
        );
        let events = (lifted.iter())
            .map(|stored| self.event(stored, Some(how.clone())))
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

pub(super) fn step(plan: &Plan, step: &PlanStep, done: bool) -> Step {
    Step {
        name: step.name.clone(),
        done,
        blockers: plan.step_blockers(step),
    }
}

#[cfg(test)]
mod tests;
