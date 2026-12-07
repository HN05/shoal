//! The record of a space's progress: its plan's status and steps, with
//! its blockers in order, each beside the step it blocks.
use std::collections::{BTreeSet, HashMap};

use anyhow::{Result, bail};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_store::among::Among;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::Plan;
use super::blocker_sections::Listed;
use super::blockers::{StepRef, Stored};
use super::dependencies::Pair;
use crate::{state::BlockerKind, time::UnixTime};
use shoal_protocol::progress::{DependencyState, RecordedBlocker, Recording};

shoal_store::stored_record! {
    /// A space's progress, which goes with the space.
    pub(crate) ProgressKind(StoredProgress) kind space_progress {
        const REFERENCES: &'static [Reference<StoredProgress>] = &[Reference::table(
            "space",
            ("spaces", "id"),
            |progress| Some(Key::new(progress.space_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(progress: &StoredProgress) -> Key {
            Key::new(progress.space_id.as_str())
        }

        fn space(progress: &StoredProgress) -> Option<SpaceId> {
            Some(progress.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = ProgressWriter;
    samples = tests::progress();
}

/// A space's progress record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredProgress {
    space_id: SpaceId,
    #[serde(flatten)]
    plan: Plan,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    blockers: Vec<StoredBlocker>,
    /// When the plan last changed.
    updated_at: UnixTime,
    /// The PRs show the plan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    published: bool,
}

impl StoredProgress {
    /// The plan with its blockers, and when it last changed.
    fn plan(&self) -> (Plan, UnixTime) {
        let mut plan = self.plan.clone();
        plan.blockers = self.blockers.iter().map(StoredBlocker::stored).collect();
        (plan, self.updated_at)
    }
}

/// A blocker, with the step it blocks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "BlockerFields", into = "BlockerFields")]
pub(super) struct StoredBlocker {
    blocker: Blocker,
    step: Option<StepRef>,
}

/// A blocker as its record keeps it, naming its step by key or by name.
#[derive(Serialize, Deserialize, JsonSchema)]
struct BlockerFields {
    #[serde(flatten)]
    blocker: Blocker,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    step_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    step_name: Option<String>,
}

impl TryFrom<BlockerFields> for StoredBlocker {
    type Error = anyhow::Error;

    fn try_from(fields: BlockerFields) -> Result<Self> {
        let step = match (fields.step_key, fields.step_name) {
            (Some(key), None) => Some(StepRef::Key(key)),
            (None, Some(name)) => Some(StepRef::Name(name)),
            (None, None) => None,
            (Some(_), Some(_)) => bail!("a blocker names its step by key or by name, not both"),
        };
        let blocker = fields.blocker;
        Ok(Self { blocker, step })
    }
}

impl From<StoredBlocker> for BlockerFields {
    fn from(stored: StoredBlocker) -> Self {
        let (step_key, step_name) = match stored.step {
            Some(StepRef::Key(key)) => (Some(key), None),
            Some(StepRef::Name(name)) => (None, Some(name)),
            None => (None, None),
        };
        let blocker = stored.blocker;
        Self {
            blocker,
            step_key,
            step_name,
        }
    }
}

impl StoredBlocker {
    fn of(stored: &Stored) -> Self {
        Self {
            blocker: Blocker::from(&stored.blocker),
            step: stored.step.clone(),
        }
    }

    fn stored(&self) -> Stored {
        let blocker = RecordedBlocker::from(self.blocker.clone());
        Stored {
            item: Stored::item_of(&blocker),
            blocker,
            step: self.step.clone(),
        }
    }
}

/// What a blocker's record holds beside its step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(super) struct Blocker {
    kind: BlockerKind,
    target: String,
    name: String,
    reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lookup_failed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recorded: Option<Recording>,
}

impl From<&RecordedBlocker> for Blocker {
    fn from(blocker: &RecordedBlocker) -> Self {
        let RecordedBlocker {
            kind,
            target,
            name,
            reason,
            lookup_failed,
            recorded,
        } = blocker.clone();
        Self {
            kind,
            target,
            name,
            reason,
            lookup_failed,
            recorded,
        }
    }
}

impl From<Blocker> for RecordedBlocker {
    fn from(blocker: Blocker) -> Self {
        let Blocker {
            kind,
            target,
            name,
            reason,
            lookup_failed,
            recorded,
        } = blocker;
        Self {
            kind,
            target,
            name,
            reason,
            lookup_failed,
            recorded,
        }
    }
}

/// The plan with its blockers, and when it last changed.
pub(super) fn stored(state: &State, id: &SpaceId) -> Option<(Plan, UnixTime)> {
    let progress = state.get::<ProgressKind>(&Key::new(id.as_str()))?;
    Some(progress.plan())
}

/// The plans [`stored`] reads, of each space `among` covers that has one.
pub(super) fn stored_among(state: &State, among: &Among) -> HashMap<SpaceId, (Plan, UnixTime)> {
    (among.ids().iter())
        .filter_map(|id| Some((id.clone(), stored(state, id)?)))
        .collect()
}

/// The plan of every space that has one.
pub(super) fn every(state: &State) -> Vec<(SpaceId, (Plan, UnixTime))> {
    (state.all::<ProgressKind>())
        .map(|progress| (progress.space_id.clone(), progress.plan()))
        .collect()
}

/// Replaces the plan, which changed at `now` and is yet to be published.
pub(super) fn write(db: &Write<'_>, id: &SpaceId, plan: &Plan, now: UnixTime) {
    let progress = StoredProgress {
        space_id: id.clone(),
        plan: Plan {
            blockers: Vec::new(),
            ..plan.clone()
        },
        blockers: plan.blockers.iter().map(StoredBlocker::of).collect(),
        updated_at: now,
        published: false,
    };
    db.put(&ProgressWriter::new(), progress);
}

/// The dependencies that blockers of any space tie.
pub(super) fn tied_dependencies(state: &State) -> BTreeSet<Pair> {
    (dependencies(state).into_iter())
        .map(|(pair, _)| pair)
        .collect()
}

/// The dependencies that blockers of any space wait to be written.
pub(super) fn waiting_dependencies(state: &State) -> BTreeSet<Pair> {
    (dependencies(state).into_iter())
        .filter(|(_, state)| *state == DependencyState::Writing)
        .map(|(pair, _)| pair)
        .collect()
}

/// Each blocker's dependency, of every space, with where Shoal's part in
/// it stands.
fn dependencies(state: &State) -> Vec<(Pair, DependencyState)> {
    let blockers = state
        .all::<ProgressKind>()
        .flat_map(|progress| &progress.blockers);
    blockers
        .filter_map(|stored| {
            let blocker = RecordedBlocker::from(stored.blocker.clone());
            let item = Stored::item_of(&blocker)?;
            match blocker.recorded? {
                Recording::Dependency { issue, state } => Some((Pair::of(&issue, &item), state)),
                Recording::Section { .. } | Recording::ShoalOnly { .. } => None,
            }
        })
        .collect()
}

/// The blockers of every space that a "Blocked by" section lists, each
/// space's in order.
pub(super) fn listed_blockers(state: &State) -> Vec<Listed> {
    let mut spaces: Vec<_> = state.all::<ProgressKind>().collect();
    spaces.sort_by(|a, b| a.space_id.cmp(&b.space_id));
    (spaces.into_iter())
        .flat_map(|progress| {
            (progress.blockers.iter()).map(|blocker| Listed {
                space: progress.space_id.clone(),
                stored: blocker.stored(),
            })
        })
        .filter(|listed| listed.stored.section().is_some())
        .collect()
}

/// The number of each space that has one.
pub(super) fn space_numbers(db: &Connection) -> Result<HashMap<SpaceId, SpaceNumber>> {
    Ok(db
        .prepare_cached("SELECT id,number FROM spaces WHERE number IS NOT NULL")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Record that the PRs show the plan the space's record keeps.
pub(super) fn mark_published(db: &Write<'_>, id: &SpaceId) {
    let Some(progress) = db
        .state()
        .get::<ProgressKind>(&Key::new(id.as_str()))
        .cloned()
    else {
        return;
    };
    let published = true;
    db.put(
        &ProgressWriter::new(),
        StoredProgress {
            published,
            ..progress
        },
    );
}

/// The spaces whose PRs do not yet show their latest plan.
pub(super) fn unpublished(state: &State) -> Vec<SpaceId> {
    (state.all::<ProgressKind>())
        .filter(|progress| !progress.published)
        .map(|progress| progress.space_id.clone())
        .collect()
}

#[cfg(test)]
mod tests;
