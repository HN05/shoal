//! The executions spaces record, and the reads of them that the subsystems
//! tracking agents share.
use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_core::process::identity::Identity;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::agent::{Agent, ModelChoice};
use shoal_protocol::config::modes::ModeName;
use shoal_protocol::model::Execution;
use shoal_protocol::state::ExecutionState;

use crate::origins::StoredOrigin;
use crate::records::Json;

crate::stored_record! {
    /// What an execution keeps beside its space and state: its processes,
    /// where it runs, and the agent it runs.
    pub ExecutionRecord(StoredExecution) in executions.record;
    samples = tests::executions();
}

/// What an execution's row keeps in its record.
#[derive(Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct StoredExecution {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrapper: Option<Identity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child: Option<Identity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<StoredOrigin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    /// Each key its `--permission` narrowing sets, with its value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub narrowing: BTreeMap<String, String>,
}

impl StoredExecution {
    /// The record that keeps what `execution` holds beside its space and
    /// state.
    pub fn of(execution: &Execution) -> Self {
        Self {
            wrapper: execution.wrapper.clone(),
            child: execution.child.clone(),
            group_id: execution.group_id,
            origin: execution.origin.as_ref().map(StoredOrigin::of),
            agent: execution.agent.clone(),
            model: execution.model.model.clone(),
            effort: execution.model.effort.clone(),
            mode: execution.mode.clone(),
            narrowing: crate::narrowings::narrowing_keys(&execution.narrowing),
        }
    }
}

pub const EXECUTION_COLUMNS: &str = "id,space_id,state,record";

pub fn execution(row: &Row<'_>) -> rusqlite::Result<Execution> {
    let StoredExecution {
        wrapper,
        child,
        group_id,
        origin,
        agent,
        model,
        effort,
        mode,
        narrowing,
    } = record(row)?;
    Ok(Execution {
        id: row.get("id")?,
        space_id: row.get("space_id")?,
        state: row.get("state")?,
        wrapper,
        child,
        group_id,
        origin: origin.map(StoredOrigin::origin),
        agent,
        model: ModelChoice { model, effort },
        mode,
        narrowing: crate::narrowings::assigned(narrowing).map_err(|error| {
            let index = row.as_ref().column_index("record").unwrap_or_default();
            rusqlite::Error::FromSqlConversionFailure(index, Type::Text, error.into())
        })?,
        stopped: None,
    })
}

/// The record `row` keeps.
pub fn record(row: &Row<'_>) -> rusqlite::Result<StoredExecution> {
    Ok(row.get::<_, Json<ExecutionRecord>>("record")?.into_inner())
}

fn executions_query() -> String {
    format!("SELECT {EXECUTION_COLUMNS} FROM executions WHERE space_id=?1")
}

pub fn find_execution(db: &Connection, id: &ExecutionId) -> Result<Option<Execution>> {
    Ok(db
        .query_row(
            &format!("SELECT {EXECUTION_COLUMNS} FROM executions WHERE id=?1"),
            [id],
            execution,
        )
        .optional()?)
}

/// The executions of the space `space_id`.
pub fn executions(db: &Connection, space_id: &SpaceId) -> Result<Vec<Execution>> {
    Ok(db
        .prepare(&executions_query())?
        .query_map([space_id], execution)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The wrappers of the recorded executions that run an agent.
pub fn agent_wrappers(db: &Connection) -> Result<Vec<Identity>> {
    Ok((records(db)?.into_iter())
        .filter(|(_, _, record)| record.agent.is_some())
        .filter_map(|(_, _, record)| record.wrapper)
        .collect())
}

/// Each execution's space and state, with its record.
fn records(db: &Connection) -> Result<Vec<(SpaceId, ExecutionState, StoredExecution)>> {
    let mut statement = db.prepare_cached("SELECT space_id,state,record FROM executions")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, record(row)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A recorded execution that runs an agent.
pub struct AgentExecution {
    pub agent: Agent,
    pub state: ExecutionState,
    /// Whether its wrapper runs the agent now, rather than waiting to start
    /// it or to restore one protection stopped.
    pub started: bool,
}

impl AgentExecution {
    /// How much the execution says about its space's agent: one that
    /// runs, then one not known to, then a wrapper without one.
    fn weight(&self) -> u8 {
        match (self.state, self.started) {
            (ExecutionState::Running, true) => 2,
            (ExecutionState::Unknown, _) => 1,
            (ExecutionState::Running, false) => 0,
        }
    }
}

/// The agent execution saying most about each space's agent, by space ID.
pub fn agent_executions(db: &Connection) -> Result<HashMap<SpaceId, AgentExecution>> {
    let mut agents: HashMap<SpaceId, AgentExecution> = HashMap::new();
    for (space, state, record) in records(db)? {
        let Some(agent) = record.agent else {
            continue;
        };
        let execution = AgentExecution {
            agent,
            state,
            started: record.child.is_some(),
        };
        match agents.get(&space) {
            Some(known) if known.weight() >= execution.weight() => {}
            _ => {
                agents.insert(space, execution);
            }
        }
    }
    Ok(agents)
}

/// The executions of the spaces `among` covers.
pub fn executions_among(db: &Connection, among: &crate::among::Among) -> Result<Vec<Execution>> {
    let sql = format!(
        "SELECT {EXECUTION_COLUMNS} FROM executions WHERE {}",
        crate::among::Among::condition("space_id")
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_map([among], execution)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn all_executions(db: &Connection) -> Result<Vec<Execution>> {
    Ok(db
        .prepare(&format!("SELECT {EXECUTION_COLUMNS} FROM executions"))?
        .query_map([], execution)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Each recorded execution's ID, with the space it runs in.
pub fn execution_spaces(db: &Connection) -> Result<Vec<(ExecutionId, SpaceId)>> {
    Ok(db
        .prepare("SELECT id,space_id FROM executions ORDER BY rowid")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
