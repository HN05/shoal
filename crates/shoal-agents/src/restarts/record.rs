//! The store side of the restarts the daemon took for later: one per space.
//! Each record takes a new generation, which tells a newer request's record
//! from the one it replaced. A restart the daemon began stays recorded until
//! the agent's restore applies its options, so a wrapper that reattaches
//! meanwhile reads it.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::config::permissions::PermissionChange;
use shoal_store::Write;
use shoal_store::among::Among;
use shoal_store::records::Json;
use std::collections::HashSet;

use crate::follow_ups::FollowUps;
use crate::model::AgentRestart;
use crate::time::UnixTime;
use shoal_daemon_base::signals::Wake;

shoal_store::stored_record! {
    /// How a space's agent restarts, as the restart the daemon took for
    /// later keeps it.
    RestartRecord(StoredRestart) in agent_restarts.restart;
    schema = crate::SCHEMA;
    samples = tests::restarts();
}

/// What a restart's row keeps of its [`AgentRestart`].
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredRestart {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    wait: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    in_place: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sequential: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    change: Option<PermissionChange>,
}

impl StoredRestart {
    fn column(restart: &AgentRestart) -> Json<RestartRecord> {
        let AgentRestart {
            wait,
            in_place,
            sequential,
            change,
        } = restart.clone();
        Json::new(Self {
            wait,
            in_place,
            sequential,
            change,
        })
    }

    fn restart(stored: Json<RestartRecord>) -> AgentRestart {
        let Self {
            wait,
            in_place,
            sequential,
            change,
        } = stored.into_inner();
        AgentRestart {
            wait,
            in_place,
            sequential,
            change,
        }
    }
}

/// A restart the daemon took for later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub space_id: SpaceId,
    /// The execution the agent ran as when the restart was asked for, which
    /// one a restart runs it as later followed.
    pub execution: ExecutionId,
    pub restart: AgentRestart,
    /// The space whose process asked for it; none for the user.
    pub asked_by: Option<SpaceId>,
    /// The daemon began it, so it goes on until the agent's restore
    /// applies its options or the agent goes.
    pub begun: bool,
}

/// Keep `recorded` for later, not begun, replacing what the space had. The
/// watcher of turn ends acts on it.
pub fn keep(db: &Write<'_>, recorded: &Recorded) -> Result<FollowUps> {
    put(db, recorded)?;
    Ok(FollowUps::wake(Wake::Agents))
}

/// Record `recorded`, not begun, replacing what the space had, returning
/// the generation it takes.
pub(super) fn put(db: &Write<'_>, recorded: &Recorded) -> Result<String> {
    let generation = uuid::Uuid::new_v4().to_string();
    db.execute(
        "INSERT INTO agent_restarts(space_id,restart,asked_by,recorded_at,generation,execution)
         VALUES (?1,?2,?3,?4,?5,?6)
         ON CONFLICT(space_id) DO UPDATE SET restart=excluded.restart,asked_by=excluded.asked_by,
            generation=excluded.generation,execution=excluded.execution,begun=0",
        params![
            recorded.space_id,
            StoredRestart::column(&recorded.restart),
            SpaceId::or_root(recorded.asked_by.as_ref()),
            UnixTime::now(),
            generation,
            recorded.execution,
        ],
    )?;
    Ok(generation)
}

/// Record `recorded` as begun, replacing what the space had, returning the
/// generation it takes.
pub fn put_begun(db: &Write<'_>, recorded: &Recorded) -> Result<String> {
    let generation = put(db, recorded)?;
    begin(db, &recorded.space_id, &generation)?;
    Ok(generation)
}

/// The restart recorded for the space `id`, which it no longer has.
pub fn take(db: &Write<'_>, id: &SpaceId) -> Result<Option<Recorded>> {
    let recorded = find(db, id)?;
    db.execute("DELETE FROM agent_restarts WHERE space_id=?1", [id])?;
    Ok(recorded)
}

/// The restart recorded for the space `id` that the daemon keeps for
/// later, which it no longer has; one it began goes on.
pub fn take_kept(db: &Write<'_>, id: &SpaceId) -> Result<Option<Recorded>> {
    let kept = find(db, id)?.filter(|recorded| !recorded.begun);
    db.execute(
        "DELETE FROM agent_restarts WHERE space_id=?1 AND begun=0",
        [id],
    )?;
    Ok(kept)
}

/// The restart recorded for the space `id`, with its generation, if it has
/// one.
pub fn find_generation(db: &Connection, id: &SpaceId) -> Result<Option<(Recorded, String)>> {
    let Some(recorded) = find(db, id)? else {
        return Ok(None);
    };
    let generation = db.query_row(
        "SELECT generation FROM agent_restarts WHERE space_id=?1",
        [id],
        |row| row.get(0),
    )?;
    Ok(Some((recorded, generation)))
}

/// Forget the restart recorded for the space `id` if it is still of
/// `generation`, which a newer request's record replaces.
pub fn take_generation(db: &Write<'_>, id: &SpaceId, generation: &str) -> Result<()> {
    db.execute(
        "DELETE FROM agent_restarts WHERE space_id=?1 AND generation=?2",
        params![id, generation],
    )?;
    Ok(())
}

/// Mark the restart of `generation` recorded for the space `id` as begun,
/// which a wrapper that reattaches to the next daemon continues.
pub fn begin(db: &Write<'_>, id: &SpaceId, generation: &str) -> Result<()> {
    db.execute(
        "UPDATE agent_restarts SET begun=1 WHERE space_id=?1 AND generation=?2",
        params![id, generation],
    )?;
    Ok(())
}

/// The begun restart recorded for the agent that runs as `execution`,
/// which its wrapper continues.
pub fn begun(db: &Connection, execution: &ExecutionId) -> Result<Option<AgentRestart>> {
    let restart = db
        .query_row(
            "SELECT restart FROM agent_restarts WHERE execution=?1 AND begun=1",
            [execution],
            |row| row.get(0),
        )
        .optional()?;
    Ok(restart.map(StoredRestart::restart))
}

/// Forget the begun restart recorded for the agent that runs as
/// `execution`, whose restore applied its options.
pub fn applied(db: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    db.execute(
        "DELETE FROM agent_restarts WHERE execution=?1 AND begun=1",
        [execution],
    )?;
    Ok(())
}

/// Let the restart begun for the agent that runs as `execution` begin
/// again, as its wrapper still runs the agent it never stopped.
pub fn undelivered(db: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    db.execute(
        "UPDATE agent_restarts SET begun=0 WHERE execution=?1",
        [execution],
    )?;
    Ok(())
}

/// Follow the agent that ran as `from` to `to`, the execution a new
/// wrapper runs it as after a restart, whose registration applied the
/// options of the restart begun for it.
pub fn follow(db: &Write<'_>, from: &ExecutionId, to: &ExecutionId) -> Result<()> {
    applied(db, from)?;
    db.execute(
        "UPDATE agent_restarts SET execution=?2 WHERE execution=?1",
        params![from, to],
    )?;
    Ok(())
}

/// How the agent of the space `id` restarts once the daemon acts on the
/// restart it keeps for later, if it does; one it began is under way.
pub fn current(db: &Connection, id: &SpaceId) -> Result<Option<AgentRestart>> {
    let kept = find(db, id)?.filter(|recorded| !recorded.begun);
    Ok(kept.map(|recorded| recorded.restart))
}

/// Every recorded restart, in the order they were recorded.
pub fn all(db: &Connection) -> Result<Vec<Recorded>> {
    let rows = db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM agent_restarts ORDER BY recorded_at,rowid"
        ))?
        .query_map([], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(recorded).collect()
}

/// The restart recorded for the space `id`, if it has one.
pub fn find(db: &Connection, id: &SpaceId) -> Result<Option<Recorded>> {
    let query = format!("SELECT {COLUMNS} FROM agent_restarts WHERE space_id=?1");
    let found = db.prepare_cached(&query)?.query_row([id], row).optional()?;
    found.map(recorded).transpose()
}

/// The spaces `among` covers whose agent a restart the daemon began
/// replaces.
pub fn restarting_among(db: &Connection, among: &Among) -> Result<HashSet<SpaceId>> {
    let sql = format!(
        "SELECT space_id FROM agent_restarts WHERE begun AND {}",
        Among::condition("space_id")
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_map([among], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

const COLUMNS: &str = "space_id,execution,restart,asked_by,begun";

/// A row of [`COLUMNS`].
type Row = (SpaceId, ExecutionId, Json<RestartRecord>, SpaceId, bool);

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
    ))
}

fn recorded((space_id, execution, restart, asked_by, begun): Row) -> Result<Recorded> {
    Ok(Recorded {
        space_id,
        execution,
        restart: StoredRestart::restart(restart),
        asked_by: asked_by.unless_root(),
        begun,
    })
}

#[cfg(test)]
mod tests;
