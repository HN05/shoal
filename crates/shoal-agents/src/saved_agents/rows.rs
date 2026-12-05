//! The rows of `saved_work`: one per stopped agent, last session or stopped
//! command, and the reads other subsystems reach through their interfaces.
//! Its submodules hold the writers, which return the agents' follow-ups.
use std::collections::{BTreeMap, HashMap};

use anyhow::{Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::permissions::PermissionsConfig;
use shoal_protocol::executions::{Restorer, Stage};
use shoal_store::among::Among;
use shoal_store::records::Json;
use shoal_store::transitions::Transition;
use shoal_store::{Write, exists};

use super::stored::{AgentDetails, SavedDetails, SavedWorkRecord};
use crate::execution::recovery::{SavedEntry, SavedStage, SavedValue};

mod changes;
mod claims;
mod forgetting;
mod saving;

pub use changes::{
    change_permission, clear_load_mark, clear_restore_request, keep_as_last_session, keep_turn,
    name_cancellation, paused_unheard, request_restore,
};
pub use claims::{
    claim, claim_of, claims_in, claims_in_any, refuse_claimed, release_with_execution,
};
pub use forgetting::{discard_undelivered, forget, forget_last_sessions, forget_tracked};
pub use saving::{Restore, save_agent, save_command, save_last_session};

shoal_store::lifecycle! {
    pub SavedLifecycle(SavedStage) in saved_work.stage by execution_id: ExecutionId {
        Stopping => Stopped, LastSession;
        Stopped => LastSession;
    }
    schema = crate::migrations::SCHEMA;
}

/// A row as its writers read it back.
struct Saved {
    space: SpaceId,
    stage: SavedStage,
    restorer: Restorer,
    claim: Option<ClaimId>,
    details: SavedDetails,
}

/// Stopped agents before last sessions before stopped commands, each by
/// execution.
const ORDER: &str = "ORDER BY space_id, stage IN ('stopping','stopped') DESC, \
     stage='last_session' DESC, execution_id";

const COLUMNS: &str = "execution_id,space_id,stage,restorer,claim,record";

fn saved(row: &Row<'_>) -> rusqlite::Result<(ExecutionId, Saved)> {
    let details = row.get::<_, Json<SavedWorkRecord>>("record")?.into_inner();
    let saved = Saved {
        space: row.get("space_id")?,
        stage: row.get("stage")?,
        restorer: row.get("restorer")?,
        claim: row.get("claim")?,
        details,
    };
    Ok((row.get("execution_id")?, saved))
}

impl Saved {
    /// This row as other code reads it.
    fn entry(self, execution: ExecutionId) -> SavedEntry {
        let saved_at = self.details.saved_at();
        let value = match (self.details, self.stage) {
            (SavedDetails::Command { argv, .. }, _) => SavedValue::Command(argv),
            (SavedDetails::Agent(agent), SavedStage::LastSession) => {
                SavedValue::LastSession(Box::new(agent.last_session(execution.clone())))
            }
            (SavedDetails::Agent(agent), stage) => {
                SavedValue::Stopped(Box::new(agent.record(stop_stage(stage))))
            }
        };
        SavedEntry {
            execution,
            saved_at,
            restorer: self.restorer,
            claimed: self.claim.is_some(),
            value,
        }
    }

    fn agent(&self) -> Option<&AgentDetails> {
        match &self.details {
            SavedDetails::Agent(agent) => Some(agent),
            SavedDetails::Command { .. } => None,
        }
    }
}

/// The stop's stage a stopped agent's row at `stage` records.
fn stop_stage(stage: SavedStage) -> Stage {
    match stage {
        SavedStage::Stopping => Stage::Stopping,
        _ => Stage::Stopped,
    }
}

/// The row's stage for a stopped agent whose record says `stage`.
fn saved_stage(stage: Option<Stage>) -> SavedStage {
    match stage {
        Some(Stage::Stopping) => SavedStage::Stopping,
        Some(Stage::Stopped) | None => SavedStage::Stopped,
    }
}

/// The executions in a connected phase whose agent a stop saved before its
/// wrapper paused it, with their spaces.
pub fn pausing(db: &Connection) -> Result<HashMap<ExecutionId, SpaceId>> {
    let mut statement = db.prepare_cached(
        "SELECT e.id,e.space_id FROM executions e
            JOIN saved_work w ON w.execution_id=e.id
            WHERE e.state<>?1 AND w.stage=?2",
    )?;
    let rows = statement.query_map(
        params![crate::state::ExecutionState::Unknown, SavedStage::Stopping],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What the space saved: its stopped agents, then its last sessions, then
/// its stopped commands.
pub fn of_space(db: &Connection, space: &SpaceId) -> Result<Vec<SavedEntry>> {
    Ok((of_space_rows(db, space)?.into_iter())
        .map(|(execution, saved)| saved.entry(execution))
        .collect())
}

/// What each space `among` covers that saved anything saved, as
/// [`of_space`] lists it.
pub fn of_spaces(db: &Connection, among: &Among) -> Result<HashMap<SpaceId, Vec<SavedEntry>>> {
    let condition = Among::condition("space_id");
    let sql = format!("SELECT {COLUMNS} FROM saved_work WHERE {condition} {ORDER}");
    grouped(db.prepare_cached(&sql)?.query_map([among], saved)?)
}

/// What each space that saved anything saved, as [`of_space`] lists it.
pub fn by_space(db: &Connection) -> Result<HashMap<SpaceId, Vec<SavedEntry>>> {
    let sql = format!("SELECT {COLUMNS} FROM saved_work {ORDER}");
    grouped(db.prepare_cached(&sql)?.query_map([], saved)?)
}

/// The entries `rows` hold, by space.
fn grouped(
    rows: impl Iterator<Item = rusqlite::Result<(ExecutionId, Saved)>>,
) -> Result<HashMap<SpaceId, Vec<SavedEntry>>> {
    let mut by_space: HashMap<SpaceId, Vec<SavedEntry>> = HashMap::new();
    for row in rows {
        let (execution, saved) = row?;
        let space = saved.space.clone();
        by_space
            .entry(space)
            .or_default()
            .push(saved.entry(execution));
    }
    Ok(by_space)
}

/// What `execution` saved, in the space it saved it in.
pub fn of_execution(
    db: &Connection,
    execution: &ExecutionId,
) -> Result<Option<(SpaceId, SavedEntry)>> {
    Ok(read(db, execution)?.map(|saved| (saved.space.clone(), saved.entry(execution.clone()))))
}

/// What `execution` saved in `space`; none for what it saved in another.
pub fn of_execution_in(
    db: &Connection,
    space: &SpaceId,
    execution: &ExecutionId,
) -> Result<Option<SavedEntry>> {
    let saved = read(db, execution)?.filter(|saved| saved.space == *space);
    Ok(saved.map(|saved| saved.entry(execution.clone())))
}

/// Those of `executions` that saved something in `space`, so a request
/// that names its space acts on no other's rows.
fn executions_in(
    db: &Connection,
    space: &SpaceId,
    executions: &[ExecutionId],
) -> Result<Vec<ExecutionId>> {
    let mut found = Vec::new();
    for execution in executions {
        if read(db, execution)?.is_some_and(|saved| saved.space == *space) {
            found.push(execution.clone());
        }
    }
    Ok(found)
}

/// Those of `executions` whose saved work in `space` an agent's start may
/// take: what a restore claimed, what a restore the agent queue holds
/// restores, and, for a start whose caller may restore the space, what
/// no claim holds (`unclaimed`). A start names no other's, as only a
/// restore takes saved work. Refuses a saved agent whose permissions are
/// no longer the `narrowing` the starting agent runs with, as once a
/// daemon restart released its claim and a change landed before another
/// resume claimed it again: that change waits for the next resume.
pub fn restored_by_start(
    db: &Connection,
    space: &SpaceId,
    executions: &[ExecutionId],
    (narrowing, unclaimed): (Option<&PermissionsConfig>, bool),
) -> Result<Vec<ExecutionId>> {
    let queued = crate::queue::store::restoring(db)?;
    let queues = |execution: &ExecutionId| {
        (queued.iter())
            .any(|(queued_in, restores)| queued_in == space && restores.as_ref() == Some(execution))
    };
    let mut taken = Vec::new();
    for execution in executions {
        let Some(saved) = read(db, execution)?.filter(|saved| saved.space == *space) else {
            continue;
        };
        if !(saved.claim.is_some() || queues(execution) || unclaimed) {
            continue;
        }
        if let (Some(agent), Some(narrowing)) = (saved.agent(), narrowing) {
            ensure!(
                agent.narrowing == *narrowing,
                "the permissions of what execution {execution} saved changed since its restore read them"
            );
        }
        taken.push(execution.clone());
    }
    Ok(taken)
}

fn read(db: &Connection, execution: &ExecutionId) -> Result<Option<Saved>> {
    let sql = format!("SELECT {COLUMNS} FROM saved_work WHERE execution_id=?1");
    let row = db.query_row(&sql, [execution], saved).optional()?;
    Ok(row.map(|(_, saved)| saved))
}

/// The variables each of the space's agents that the agent queue restores
/// starts with, by execution.
pub fn restore_requests(
    db: &Connection,
    space: &SpaceId,
) -> Result<Vec<(ExecutionId, BTreeMap<String, String>)>> {
    Ok((of_space_rows(db, space)?.into_iter())
        .filter(|(_, saved)| saved.restorer == Restorer::Queue)
        .filter_map(|(execution, saved)| Some((execution, saved.agent()?.environment.clone())))
        .collect())
}

fn of_space_rows(db: &Connection, space: &SpaceId) -> Result<Vec<(ExecutionId, Saved)>> {
    let sql = format!("SELECT {COLUMNS} FROM saved_work WHERE space_id=?1 {ORDER}");
    let mut statement = db.prepare(&sql)?;
    let rows = statement.query_map([space], saved)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn insert(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    stage: SavedStage,
    restorer: Restorer,
    record: &Json<SavedWorkRecord>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO saved_work(execution_id,space_id,stage,restorer,record) VALUES (?1,?2,?3,?4,?5)",
        params![execution, space, stage, restorer, record],
    )?;
    Ok(())
}

fn update(
    tx: &Write<'_>,
    execution: &ExecutionId,
    restorer: Restorer,
    record: &Json<SavedWorkRecord>,
) -> Result<()> {
    tx.execute(
        "UPDATE saved_work SET restorer=?2, record=?3 WHERE execution_id=?1",
        params![execution, restorer, record],
    )?;
    Ok(())
}

/// Refuse a stage the row did not move to; a row already there is fine.
fn moved(transition: Transition<SavedStage>, execution: &ExecutionId) -> Result<()> {
    match transition {
        Transition::Moved | Transition::Stale(_) => Ok(()),
        Transition::Gone => bail!("what execution {execution} saved is gone"),
    }
}

fn space_exists(db: &Connection, space: &SpaceId) -> Result<bool> {
    exists(db, "SELECT 1 FROM spaces WHERE id=?1", [space])
}

#[cfg(test)]
mod tests;
