//! How the store keeps each space's last reported turn state: core's row
//! holds the state and the execution that reported it, which core's
//! triggers and reads name, and the agents schema keeps the rest in a
//! record keyed on that row, and the space's turn count apart, so the count
//! outlasts the state.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::Write;
use shoal_store::among::Among;
use shoal_store::records::Json;

use crate::state::{AgentState, ExecutionState};
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a space's last reported turn state keeps beside its state and
    /// execution.
    pub StateRecord(StoredState) in agent_states.record;
    schema = crate::SCHEMA;
    samples = vec![
        StoredState {
            since: UnixTime::from_seconds(1_795_721_037),
            prompt_cache_expires_at: Some(UnixTime::from_seconds(1_795_721_337)),
            interrupted: true,
        },
        StoredState {
            since: UnixTime::from_seconds(1_795_721_037),
            prompt_cache_expires_at: None,
            interrupted: false,
        },
    ];
}

shoal_store::stored_record! {
    /// How many turns a space's agents started.
    pub TurnRecord(StoredTurn) in space_turns.record;
    schema = crate::SCHEMA;
    samples = vec![StoredTurn { turn: 3 }];
}

/// What a state's row keeps in its record.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredState {
    since: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prompt_cache_expires_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    interrupted: bool,
}

/// What a space's turn count's row keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredTurn {
    turn: i64,
}

/// The state a space recorded last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Recorded {
    pub state: AgentState,
    /// The execution that reported it, none for an agent Shoal did not
    /// launch.
    pub execution: Option<ExecutionId>,
    /// Since when the agent is in the state.
    pub since: UnixTime,
    pub prompt_cache_expires_at: Option<UnixTime>,
    /// Whether an interrupt ended the execution's last turn.
    pub interrupted: bool,
}

const SELECT: &str = "SELECT s.space_id,s.state,s.execution_id,a.record
    FROM space_agent_state s JOIN agent_states a ON a.space_id=s.space_id";

fn recorded_row(row: &Row<'_>) -> rusqlite::Result<(SpaceId, Recorded)> {
    let StoredState {
        since,
        prompt_cache_expires_at,
        interrupted,
    } = row.get::<_, Json<StateRecord>>("record")?.into_inner();
    let recorded = Recorded {
        state: row.get("state")?,
        execution: row.get("execution_id")?,
        since,
        prompt_cache_expires_at,
        interrupted,
    };
    Ok((row.get("space_id")?, recorded))
}

/// The state the space `id` recorded last.
pub(crate) fn recorded(db: &Connection, id: &SpaceId) -> Result<Option<Recorded>> {
    let found = db
        .prepare_cached(&format!("{SELECT} WHERE s.space_id=?1"))?
        .query_row([id], recorded_row)
        .optional()?;
    Ok(found.map(|(_, recorded)| recorded))
}

/// The state the agent `execution` runs reported last, with its space.
pub(crate) fn reported_by(
    db: &Connection,
    execution: &ExecutionId,
) -> Result<Option<(SpaceId, Recorded)>> {
    Ok(db
        .prepare_cached(&format!("{SELECT} WHERE s.execution_id=?1"))?
        .query_row([execution], recorded_row)
        .optional()?)
}

/// Every space's last recorded state.
pub(crate) fn all(db: &Connection) -> Result<Vec<(SpaceId, Recorded)>> {
    let mut statement = db.prepare_cached(SELECT)?;
    let rows = statement.query_map([], recorded_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The last recorded states, of every space or only `id`, that an agent
/// can still be in: one reported from outside a tracked execution, or from
/// one a wrapper reports for.
pub(crate) fn current(db: &Connection, id: Option<&SpaceId>) -> Result<Vec<(SpaceId, Recorded)>> {
    let mut statement = db.prepare_cached(&current_where("(?1 IS NULL OR s.space_id=?1)"))?;
    let rows = statement.query_map(params![id, ExecutionState::Unknown], recorded_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The states [`current`] reads, of the spaces `among` covers.
pub(crate) fn current_among(db: &Connection, among: &Among) -> Result<Vec<(SpaceId, Recorded)>> {
    let mut statement = db.prepare_cached(&current_where(&Among::condition("s.space_id")))?;
    let rows = statement.query_map(params![among, ExecutionState::Unknown], recorded_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The last recorded states an agent can still be in where `condition`
/// holds, with the running state bound as `?2`.
fn current_where(condition: &str) -> String {
    format!(
        "{SELECT} LEFT JOIN executions e ON e.id=s.execution_id
         WHERE (s.execution_id IS NULL OR e.state<>?2) AND {condition}"
    )
}

/// Record `recorded` as the space `id`'s last state.
pub(crate) fn put(db: &Write<'_>, id: &SpaceId, recorded: &Recorded) -> Result<()> {
    let stored = StoredState {
        since: recorded.since,
        prompt_cache_expires_at: recorded.prompt_cache_expires_at,
        interrupted: recorded.interrupted,
    };
    db.execute(
        "INSERT INTO space_agent_state(space_id,state,execution_id) VALUES (?1,?2,?3)
         ON CONFLICT(space_id) DO UPDATE SET
             state=excluded.state,execution_id=excluded.execution_id",
        params![id, recorded.state, recorded.execution],
    )?;
    db.execute(
        "INSERT INTO agent_states(space_id,record) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET record=excluded.record",
        params![id, Json::<StateRecord>::new(stored)],
    )?;
    Ok(())
}

/// The turns the agents of the space `id` started, which names the turn
/// its agent is in.
pub(crate) fn turn(db: &Connection, id: &SpaceId) -> Result<i64> {
    let record = db
        .prepare_cached("SELECT record FROM space_turns WHERE space_id=?1")?
        .query_row([id], |row| row.get::<_, Json<TurnRecord>>(0))
        .optional()?;
    Ok(record.map_or(0, |record| record.into_inner().turn))
}

/// Count a turn the agent of the space `id` starts.
pub(crate) fn count_turn(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    let turn = StoredTurn {
        turn: turn(db, id)? + 1,
    };
    db.execute(
        "INSERT INTO space_turns(space_id,record) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET record=excluded.record",
        params![id, Json::<TurnRecord>::new(turn)],
    )?;
    Ok(())
}

/// Move the start of the space `id`'s state back by `by`, as though it
/// began that much earlier.
#[cfg(any(test, feature = "test-support"))]
pub fn backdate(db: &Write<'_>, id: &SpaceId, by: std::time::Duration) -> Result<()> {
    if let Some(recorded) = recorded(db, id)? {
        let since = recorded.since - by;
        put(db, id, &Recorded { since, ..recorded })?;
    }
    Ok(())
}

/// Have the prompt cache of the space `id`'s agent expire at `at`.
#[cfg(any(test, feature = "test-support"))]
pub fn expire_cache_at(db: &Write<'_>, id: &SpaceId, at: UnixTime) -> Result<()> {
    if let Some(recorded) = recorded(db, id)? {
        let prompt_cache_expires_at = Some(at);
        let recorded = Recorded {
            prompt_cache_expires_at,
            ..recorded
        };
        put(db, id, &recorded)?;
    }
    Ok(())
}
