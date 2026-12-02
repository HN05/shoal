//! The rows of a space's progress: its plan's status and steps as JSON,
//! and its blockers in a table of their own, which queries read.
use anyhow::Result;
use rusqlite::{Connection, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_store::Write;
use shoal_store::among::Among;

use std::collections::{BTreeSet, HashMap};

use super::Plan;
use super::blocker_sections::Listed;
use super::blockers::{StepRef, Stored};
use super::dependencies::Pair;
use crate::{state::BlockerKind, time::UnixTime};
use shoal_protocol::progress::{DependencyState, RecordedBlocker, Recording};
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// A space's plan without its blockers, as its progress row keeps it.
    PlanRecord(StoredPlan) in space_progress.record;
    schema = crate::SCHEMA;
    samples = tests::plans();
}

/// What a progress row's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredPlan {
    #[serde(flatten)]
    plan: Plan,
    /// When the plan last changed.
    updated_at: UnixTime,
}

shoal_store::stored_record! {
    /// A blocker as its row keeps it, beside the step it blocks.
    BlockerRecord(Blocker) in space_blockers.record;
    schema = crate::SCHEMA;
    samples = tests::blockers();
}

/// What a blocker's record holds.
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
pub(super) fn stored(db: &Connection, id: &SpaceId) -> Result<Option<(Plan, UnixTime)>> {
    Ok(stored_among(db, &Among::new([id]))?.remove(id))
}

/// The plans [`stored`] reads, of each space `among` covers that has one.
pub(super) fn stored_among(
    db: &Connection,
    among: &Among,
) -> Result<HashMap<SpaceId, (Plan, UnixTime)>> {
    let condition = Among::condition("space_id");
    let sql = format!("SELECT space_id,record FROM space_progress WHERE {condition}");
    let mut plans = HashMap::new();
    let mut statement = db.prepare_cached(&sql)?;
    let rows = statement.query_map([among], |row| {
        Ok((
            row.get::<_, SpaceId>(0)?,
            row.get::<_, Json<PlanRecord>>(1)?,
        ))
    })?;
    for row in rows {
        let (space, record) = row?;
        let StoredPlan { plan, updated_at } = record.into_inner();
        plans.insert(space, (plan, updated_at));
    }
    let sql = format!(
        "SELECT space_id,record,step_key,step_name FROM space_blockers WHERE {condition}
            ORDER BY position"
    );
    let mut statement = db.prepare_cached(&sql)?;
    let rows = statement.query_map([among], |row| {
        Ok((row.get::<_, SpaceId>(0)?, blocker(row)?))
    })?;
    for row in rows {
        let (space, blocker) = row?;
        if let Some((plan, _)) = plans.get_mut(&space) {
            plan.blockers.push(blocker);
        }
    }
    Ok(plans)
}

/// Replaces the plan, which changed at `now` and is yet to be published.
pub(super) fn write(db: &Write<'_>, id: &SpaceId, plan: &Plan, now: UnixTime) -> Result<()> {
    let stored = StoredPlan {
        plan: plan.clone(),
        updated_at: now,
    };
    db.execute(
        "INSERT INTO space_progress(space_id,record,published) VALUES (?1,?2,0)
         ON CONFLICT(space_id) DO UPDATE SET record=excluded.record,published=0",
        params![id, Json::<PlanRecord>::new(stored)],
    )?;
    db.execute("DELETE FROM space_blockers WHERE space_id=?1", [id])?;
    let mut inserting = db.prepare_cached(
        "INSERT INTO space_blockers(space_id,position,step_key,step_name,record)
         VALUES (?1,?2,?3,?4,?5)",
    )?;
    for (position, stored) in (0_i64..).zip(&plan.blockers) {
        let record = Json::<BlockerRecord>::new(Blocker::from(&stored.blocker));
        let (key, step_name) = match &stored.step {
            Some(StepRef::Key(key)) => (Some(key), None),
            Some(StepRef::Name(name)) => (None, Some(name)),
            None => (None, None),
        };
        inserting.execute(params![id, position, key, step_name, record])?;
    }
    Ok(())
}

/// The dependencies that blockers of any space tie.
pub(super) fn tied_dependencies(db: &Connection) -> Result<BTreeSet<Pair>> {
    Ok((dependencies(db)?.into_iter())
        .map(|(pair, _)| pair)
        .collect())
}

/// The dependencies that blockers of any space wait to be written.
pub(super) fn waiting_dependencies(db: &Connection) -> Result<BTreeSet<Pair>> {
    Ok((dependencies(db)?.into_iter())
        .filter(|(_, state)| *state == DependencyState::Writing)
        .map(|(pair, _)| pair)
        .collect())
}

/// Each blocker's dependency, of every space, with where Shoal's part in
/// it stands.
fn dependencies(db: &Connection) -> Result<Vec<(Pair, DependencyState)>> {
    let records = db
        .prepare_cached("SELECT record FROM space_blockers")?
        .query_map([], |row| row.get::<_, Json<BlockerRecord>>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((records.into_iter())
        .map(Json::into_inner)
        .filter_map(|record| {
            let blocker = RecordedBlocker::from(record);
            let item = Stored::item_of(&blocker)?;
            match blocker.recorded? {
                Recording::Dependency { issue, state } => Some((Pair::of(&issue, &item), state)),
                Recording::Section { .. } | Recording::ShoalOnly { .. } => None,
            }
        })
        .collect())
}

/// The blockers of every space that a "Blocked by" section lists, each
/// space's in order.
pub(super) fn listed_blockers(db: &Connection) -> Result<Vec<Listed>> {
    let rows = db
        .prepare_cached(
            "SELECT space_id,record,step_key,step_name FROM space_blockers
             ORDER BY space_id,position",
        )?
        .query_map([], |row| {
            Ok(Listed {
                space: row.get("space_id")?,
                stored: blocker(row)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((rows.into_iter())
        .filter(|listed| listed.stored.section().is_some())
        .collect())
}

/// The number of each space that has one.
pub(super) fn space_numbers(db: &Connection) -> Result<HashMap<SpaceId, SpaceNumber>> {
    Ok(db
        .prepare_cached("SELECT id,number FROM spaces WHERE number IS NOT NULL")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Record that the PRs show the plan the space's row keeps.
pub(super) fn mark_published(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    db.execute(
        "UPDATE space_progress SET published=1 WHERE space_id=?1",
        [id],
    )?;
    Ok(())
}

/// The spaces whose PRs do not yet show their latest plan.
pub(super) fn unpublished(db: &Connection) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare("SELECT space_id FROM space_progress WHERE published=0")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

fn blocker(row: &Row<'_>) -> rusqlite::Result<Stored> {
    let step = match (row.get("step_key")?, row.get("step_name")?) {
        (Some(key), _) => Some(StepRef::Key(key)),
        (None, Some(name)) => Some(StepRef::Name(name)),
        (None, None) => None,
    };
    let record: Json<BlockerRecord> = row.get("record")?;
    let blocker: RecordedBlocker = record.into_inner().into();
    Ok(Stored {
        item: Stored::item_of(&blocker),
        blocker,
        step,
    })
}

#[cfg(test)]
mod tests;
