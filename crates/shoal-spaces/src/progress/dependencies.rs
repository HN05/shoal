//! The "blocked by" dependencies that record a space's issue and PR
//! blockers on its assigned issue: which issue each goes on, which blocker
//! owns a dependency Shoal wrote, and which dependencies go when their
//! blockers do. `docs/design/progress.md` says why.
use std::collections::{BTreeSet, HashMap};

use anyhow::{Result, bail};

use super::Plan;
use super::blockers::Stored;
use crate::state::BlockerKind;
use shoal_forge_types::items::{
    dependency::{Recorded, Unrecordable},
    reference::{ItemInput, ItemRef},
};
use shoal_protocol::progress::{DependencyState, Recording, ShoalOnly};

mod forge;
mod removals;
mod writes;

pub use removals::{forget as forget_removals, queue as queue_removals, queued as queued_removals};
pub use writes::abandon as abandon_writes;

/// A dependency by the URLs of the issue it blocks, as the space links it
/// and its watches and claims name it, and of its blocker, as its target
/// holds it for the forge's requests. Pairs compare by the item the
/// blocker names, as the forge matches a listed dependency, so every way
/// of naming one item ties the same dependency.
#[derive(Debug, Clone)]
pub struct Pair {
    pub issue: String,
    pub blocker: String,
}

impl Pair {
    /// The dependency of `issue` on the blocker whose target is `blocker`.
    pub fn of(issue: &ItemRef, blocker: &str) -> Self {
        Self {
            issue: issue.url().to_owned(),
            blocker: blocker.to_owned(),
        }
    }

    fn key(&self) -> (&str, String) {
        (&self.issue, item_key(&self.blocker))
    }
}

impl PartialEq for Pair {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Pair {}

impl PartialOrd for Pair {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Pair {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}

impl std::hash::Hash for Pair {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

/// The item `url` names, as forges match a dependency's blocker: its host
/// and repository path in any letter case, and its number, whichever kind
/// of item the URL routes to, since a forge that takes PRs as blockers
/// numbers them with its issues. A URL that names no item is its own key.
fn item_key(url: &str) -> String {
    match url.parse::<ItemRef>() {
        Ok(item) => {
            let repository = item.repository();
            let (host, path) = (&repository.host, &repository.path);
            format!("{host}/{path}#{}", item.number().get()).to_ascii_lowercase()
        }
        Err(_) => url.to_owned(),
    }
}

/// Where a new blocker of `kind` is recorded, in a space whose
/// `[issue] record_blockers` is `record` and that links `assigned` as
/// assigned, for the assigned issue `chosen` names. None for a kind that
/// no dependency records. Refuses a choice among several issues that is
/// missing or names none of them.
pub fn recording(
    kind: BlockerKind,
    record: bool,
    assigned: &[ItemRef],
    chosen: Option<&ItemInput>,
) -> Result<Option<Recording>> {
    if !matches!(kind, BlockerKind::Issue | BlockerKind::Pr) {
        return Ok(None);
    }
    if !record {
        return Ok(Some(shoal_only(ShoalOnly::Setting)));
    }
    let issue = match (chosen, assigned) {
        (None, []) => return Ok(Some(shoal_only(ShoalOnly::Unassigned))),
        (None, [issue]) => issue,
        (None, _) => bail!(
            "the space has several assigned issues; --issue names the one the blocker holds \
             back: {}",
            numbers(assigned)
        ),
        (Some(chosen), _) => match assigned.iter().find(|issue| names(chosen, issue)) {
            Some(issue) => issue,
            None if assigned.is_empty() => {
                bail!("--issue {chosen}: the space has no assigned issue")
            }
            None => bail!(
                "--issue {chosen} names none of the space's assigned issues: {}",
                numbers(assigned)
            ),
        },
    };
    Ok(Some(Recording::Dependency {
        issue: issue.clone(),
        state: DependencyState::Writing,
    }))
}

fn shoal_only(reason: ShoalOnly) -> Recording {
    Recording::ShoalOnly { reason }
}

/// Whether `input` names the assigned `issue`: by its number, or by URL.
fn names(input: &ItemInput, issue: &ItemRef) -> bool {
    match input {
        ItemInput::Number(number) => issue.number().get() == *number,
        ItemInput::Url(url) => url.url().eq_ignore_ascii_case(issue.url()),
    }
}

fn numbers(issues: &[ItemRef]) -> String {
    (issues.iter())
        .map(|issue| format!("#{}", issue.number().get()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What the forge said of a dependency Shoal wrote for the blockers that
/// `pair` names.
pub type Outcome = Result<Recorded, Unrecordable>;

impl Stored {
    /// The blocker's dependency with where Shoal's part in it stands.
    fn dependency(&self) -> Option<(Pair, DependencyState)> {
        match &self.blocker.recorded {
            Some(Recording::Dependency { issue, state }) => {
                Some((Pair::of(issue, &self.blocker.target), *state))
            }
            _ => None,
        }
    }

    /// How the blocker cleared when the forge no longer records the
    /// dependency Shoal tied it to, which `removed` names.
    pub(super) fn lifted(&self, removed: &BTreeSet<Pair>) -> Option<String> {
        let (pair, state) = self.dependency()?;
        let Some(Recording::Dependency { issue, .. }) = &self.blocker.recorded else {
            return None;
        };
        (state != DependencyState::Writing && removed.contains(&pair))
            .then(|| removed_on_forge(issue))
    }

    fn set_state(&mut self, new: DependencyState) {
        if let Some(Recording::Dependency { state, .. }) = &mut self.blocker.recorded {
            *state = new;
        }
    }
}

/// What [`Plan::settled`] leaves to do.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settled {
    /// The dependencies Shoal wrote that no blocker of the plan ties any
    /// longer, to remove from the forge once no blocker of another space
    /// ties them either.
    pub removals: BTreeSet<Pair>,
    /// The queued removals a blocker ties again, which takes them over.
    pub kept: BTreeSet<Pair>,
    /// Whether a queued removal that the plan tied no longer is, which
    /// may leave it to remove now.
    pub released: bool,
    /// The dependencies blockers waited to be written that no blocker of
    /// the plan ties any longer: a write Shoal asked the forge for may have
    /// left them behind.
    pub abandoned: BTreeSet<Pair>,
    /// Whether a dependency newly waits to be written; the blocker check
    /// writes those that waited already.
    pub writes: bool,
}

impl Plan {
    /// Each blocker's dependency, with where Shoal's part in it stands.
    pub(super) fn dependencies(&self) -> impl Iterator<Item = (Pair, DependencyState)> + '_ {
        self.blockers.iter().filter_map(Stored::dependency)
    }

    /// Keep each dependency Shoal wrote, and is about to remove as
    /// `queued` holds, owned by one blocker of the plan, after the change
    /// from `before` to `self`. A blocker that ties a dependency Shoal
    /// wrote, or is about to remove, owns it, except that one still waiting
    /// for its own write leaves a queued removal alone: a queued dependency
    /// may be one Shoal only tried to write, which its write settles.
    pub(super) fn settled(mut self, before: &Plan, queued: &BTreeSet<Pair>) -> (Self, Settled) {
        let owned = |plan: &Plan| -> BTreeSet<Pair> {
            (plan.dependencies())
                .filter(|(_, state)| *state == DependencyState::Written)
                .map(|(pair, _)| pair)
                .collect()
        };
        let handed: BTreeSet<Pair> = &owned(before) - &owned(&self);
        let mut wanted = handed.clone();
        wanted.extend(queued.iter().cloned());
        let mut settled = Settled::default();
        for stored in &mut self.blockers {
            let Some((pair, state)) = stored.dependency() else {
                continue;
            };
            let takes = match state {
                DependencyState::Written => false,
                DependencyState::Writing => handed.contains(&pair),
                DependencyState::Existing => true,
            };
            if takes && wanted.remove(&pair) {
                stored.set_state(DependencyState::Written);
                // The queue's row names the blocker as it was queued.
                if let Some(row) = queued.get(&pair) {
                    settled.kept.insert(row.clone());
                }
            }
        }
        let tied: BTreeSet<Pair> = self.dependencies().map(|(pair, _)| pair).collect();
        settled.released = (before.dependencies())
            .any(|(pair, _)| queued.contains(&pair) && !tied.contains(&pair));
        settled.removals = (wanted.into_iter())
            .filter(|pair| !queued.contains(pair))
            .collect();
        let waiting = |plan: &Plan| -> BTreeSet<Pair> {
            (plan.dependencies())
                .filter(|(_, state)| *state == DependencyState::Writing)
                .map(|(pair, _)| pair)
                .collect()
        };
        settled.writes = !(&waiting(&self) - &waiting(before)).is_empty();
        settled.abandoned = &waiting(before) - &tied;
        (self, settled)
    }

    /// Record what the forge said of each dependency in `outcomes` on the
    /// blockers that still wait for it. Returns the dependencies Shoal
    /// wrote that none of them waits for any longer.
    pub(super) fn written(mut self, outcomes: &HashMap<Pair, Outcome>) -> (Self, BTreeSet<Pair>) {
        let mut orphans: BTreeSet<Pair> = (outcomes.iter())
            .filter(|(_, outcome)| **outcome == Ok(Recorded::Added))
            .map(|(pair, _)| pair.clone())
            .collect();
        for stored in &mut self.blockers {
            let Some((pair, DependencyState::Writing)) = stored.dependency() else {
                continue;
            };
            let Some(outcome) = outcomes.get(&pair) else {
                continue;
            };
            match outcome {
                Ok(Recorded::Added) if orphans.remove(&pair) => {
                    stored.set_state(DependencyState::Written);
                }
                // A second blocker of the same dependency leaves it to the
                // first.
                Ok(_) => stored.set_state(DependencyState::Existing),
                Err(refusal) => {
                    stored.blocker.recorded = Some(shoal_only(ShoalOnly::Refused(*refusal)));
                }
            }
        }
        // A blocker that ties a dependency Shoal just wrote owns it.
        for stored in &mut self.blockers {
            if let Some((pair, _)) = stored.dependency()
                && orphans.remove(&pair)
            {
                stored.set_state(DependencyState::Written);
            }
        }
        (self, orphans)
    }
}

/// How a blocker whose dependency of `issue` was removed on the forge
/// cleared, as its `blocker_cleared` event says.
pub fn removed_on_forge(issue: &ItemRef) -> String {
    format!(
        "lifted on the forge: its dependency of #{} was removed",
        issue.number().get()
    )
}

#[cfg(test)]
mod tests;
