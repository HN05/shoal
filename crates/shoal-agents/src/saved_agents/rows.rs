//! The rows of `saved_agents`: the record each keeps, the reads other
//! subsystems reach through their interfaces, and the writer.
use std::collections::HashMap;

use crate::execution::recovery::{SavedFile, SavedKind};
use anyhow::Result;
use rusqlite::{Connection, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{agent::Agent, agent_ends::EndCause, time::UnixTime};

use shoal_daemon_base::signals::Wake;
use shoal_store::{Write, among::Among, records::Json};

use crate::follow_ups::FollowUps;

shoal_store::stored_record! {
    /// A saved agent, as its row keeps it.
    pub SavedAgentRecord(SavedDetails) in saved_agents.record;
    schema = crate::migrations::SCHEMA;
    samples = tests::samples();
}

/// What a row keeps of a saved agent besides its key.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct SavedDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stopped_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cause: Option<EndCause>,
}

/// The record of the saved agent `file` lists.
fn record(file: &SavedFile) -> Json<SavedAgentRecord> {
    Json::new(SavedDetails {
        agent: file.agent.clone(),
        stopped_at: file.stopped_at,
        cause: file.cause.clone(),
    })
}

/// Stopped agents before last sessions, each by execution, as
/// [`crate::execution::recovery::saved_files`] lists them.
const ORDER: &str = "ORDER BY space_id, kind='last_session', execution_id";

fn saved_file(row: &Row<'_>) -> rusqlite::Result<SavedFile> {
    let SavedDetails {
        agent,
        stopped_at,
        cause,
    } = row.get::<_, Json<SavedAgentRecord>>("record")?.into_inner();
    Ok(SavedFile {
        execution: row.get("execution_id")?,
        kind: row.get::<_, SavedKind>("kind")?,
        agent,
        stopped_at,
        cause,
    })
}

/// The stopped agents and then the last sessions the space saved.
pub fn of_space(db: &Connection, space: &SpaceId) -> Result<Vec<SavedFile>> {
    let mut saved = of_spaces(db, &Among::new([space]))?;
    Ok(saved.remove(space).unwrap_or_default())
}

/// What each space `among` covers that saved anything saved, as
/// [`of_space`] lists it.
pub fn of_spaces(db: &Connection, among: &Among) -> Result<HashMap<SpaceId, Vec<SavedFile>>> {
    let condition = Among::condition("space_id");
    let sql = format!(
        "SELECT space_id,execution_id,kind,record FROM saved_agents WHERE {condition} {ORDER}"
    );
    grouped(db.prepare_cached(&sql)?.query([among])?)
}

/// What each space that saved anything saved, as [`of_space`] lists it.
pub fn by_space(db: &Connection) -> Result<HashMap<SpaceId, Vec<SavedFile>>> {
    let sql = format!("SELECT space_id,execution_id,kind,record FROM saved_agents {ORDER}");
    grouped(db.prepare_cached(&sql)?.query([])?)
}

/// The saved files `rows` hold, by space.
fn grouped(mut rows: rusqlite::Rows<'_>) -> Result<HashMap<SpaceId, Vec<SavedFile>>> {
    let mut saved: HashMap<SpaceId, Vec<SavedFile>> = HashMap::new();
    while let Some(row) = rows.next()? {
        let space: SpaceId = row.get("space_id")?;
        saved.entry(space).or_default().push(saved_file(row)?);
    }
    Ok(saved)
}

/// Make `files` the saved agents of `space`, waking the waits on agents when
/// that changes them. A space the store does not have keeps none.
pub fn replace(db: &Write<'_>, space: &SpaceId, files: &[SavedFile]) -> Result<FollowUps> {
    if !shoal_store::exists(db, "SELECT 1 FROM spaces WHERE id=?1", [space])? {
        return Ok(FollowUps::default());
    }
    if of_space(db, space)? == files {
        return Ok(FollowUps::default());
    }
    db.execute("DELETE FROM saved_agents WHERE space_id=?1", [space])?;
    let mut insert = db.prepare_cached(
        "INSERT INTO saved_agents(space_id,execution_id,kind,record) VALUES (?1,?2,?3,?4)",
    )?;
    for file in files {
        insert.execute(params![space, file.execution, file.kind, record(file)])?;
    }
    Ok(FollowUps::wake(Wake::Agents))
}

#[cfg(test)]
mod tests;
