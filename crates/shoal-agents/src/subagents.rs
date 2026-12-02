//! The subagents each tracked agent runs, as its hooks report their starts and
//! stops. A subagent whose stop never arrives counts until the agent's session
//! starts again or its execution ends. Once the proxy of its execution has
//! passed a request of its subagents in the current session, it counts only
//! until none has for [`LOST_AFTER`].
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::Write;
use shoal_store::records::Json;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Agents, daemon::Daemon, protocol::SubagentChange, time::UnixTime};

/// How long a subagent counts after its start and the last request of its
/// agent's subagents through the proxy: generous, since a subagent may run
/// a long tool call without one.
pub const LOST_AFTER: Duration = Duration::from_secs(60 * 60);

/// The longest subagent ID a hook reports.
const MAX_AGENT_ID_LEN: usize = 256;

impl Agents {
    /// Record `change` to the subagents of the agent `execution` runs in
    /// the space `selector` names, at `now`; a report from no execution
    /// counts none, since only an execution's agent is put to sleep.
    pub async fn report_subagent(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<ExecutionId>,
        change: SubagentChange,
        now: UnixTime,
    ) -> Result<()> {
        daemon.spaces().space(selector).await?;
        let Some(execution) = execution else {
            return Ok(());
        };
        check(&change)?;
        (self.store)
            .write(move |tx| record(tx, &execution, &change, now))
            .await
    }

    /// Record that a request of the subagents of the agent `execution` runs
    /// in the space `selector` names passed its proxy at `at`.
    pub async fn report_subagent_request(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: ExecutionId,
        at: UnixTime,
    ) -> Result<()> {
        let space = daemon.spaces().space(selector).await?.id;
        (self.store)
            .write(move |tx| record_request(tx, &space, &execution, at))
            .await
    }
}

/// Refuse `change` when it names a subagent by an ID too long to record.
fn check(change: &SubagentChange) -> Result<()> {
    if let SubagentChange::Started { agent_id } | SubagentChange::Stopped { agent_id } = change {
        ensure!(agent_id.len() <= MAX_AGENT_ID_LEN, "subagent ID too long");
    }
    Ok(())
}

/// Record `change` to the subagents of `execution` at `now`: a start or a
/// stop counts one more, and a session start stops every one that runs and
/// forgets the requests the proxy passed before it, since a restore that
/// starts it may run the agent without that proxy.
fn record(
    db: &Write<'_>,
    execution: &ExecutionId,
    change: &SubagentChange,
    now: UnixTime,
) -> Result<()> {
    match change {
        SubagentChange::Started { agent_id } | SubagentChange::Stopped { agent_id } => {
            let counted = counted(subagent(db, execution, agent_id)?, change, now);
            db.execute(
                "INSERT INTO execution_subagents(execution_id,agent_id,record)
                 SELECT id,?2,?3 FROM executions WHERE id=?1
                 ON CONFLICT(execution_id,agent_id) DO UPDATE SET record=excluded.record",
                params![execution, agent_id, Json::<SubagentRecord>::new(counted)],
            )?;
        }
        SubagentChange::SessionStarted => {
            for ((_, agent_id), subagent) in subagents(db, Some(execution))? {
                if subagent.runs() {
                    db.execute(
                        "UPDATE execution_subagents SET record=?3
                         WHERE execution_id=?1 AND agent_id=?2",
                        params![
                            execution,
                            agent_id,
                            Json::<SubagentRecord>::new(subagent.stopped())
                        ],
                    )?;
                }
            }
            db.execute(
                "DELETE FROM execution_subagent_requests WHERE execution_id=?1",
                [execution],
            )?;
        }
    }
    Ok(())
}

/// What the subagent counts after `change` at `now`: a start counts one
/// more and keeps the latest start, and a stop counts one more.
fn counted(
    previous: Option<StoredSubagent>,
    change: &SubagentChange,
    now: UnixTime,
) -> StoredSubagent {
    let previous = previous.unwrap_or(StoredSubagent {
        started_at: now,
        starts: 0,
        stops: 0,
    });
    match change {
        SubagentChange::Started { .. } => StoredSubagent {
            started_at: previous.started_at.max(now),
            starts: previous.starts + 1,
            ..previous
        },
        SubagentChange::Stopped { .. } => StoredSubagent {
            stops: previous.stops + 1,
            ..previous
        },
        SubagentChange::SessionStarted => previous,
    }
}

/// Record that a request of the subagents of `execution`, an execution of
/// the space `space`, passed its proxy at `at`, unless a later one did.
fn record_request(
    db: &Write<'_>,
    space: &SpaceId,
    execution: &ExecutionId,
    at: UnixTime,
) -> Result<()> {
    let requests = requests(db, Some(execution))?;
    let at = requests.get(execution).map_or(at, |last| at.max(*last));
    db.execute(
        "INSERT INTO execution_subagent_requests(execution_id,record)
         SELECT id,?2 FROM executions WHERE id=?1 AND space_id=?3
         ON CONFLICT(execution_id) DO UPDATE SET record=excluded.record",
        params![
            execution,
            Json::<RequestRecord>::new(StoredRequest { at }),
            space
        ],
    )?;
    Ok(())
}

/// The executions whose agent runs a subagent at `now`.
pub fn running(db: &Connection, now: UnixTime) -> Result<HashSet<ExecutionId>> {
    running_of(db, None, now)
}

/// Whether the agent of execution `id` runs a subagent at `now`.
pub fn runs_one(db: &Connection, id: &ExecutionId, now: UnixTime) -> Result<bool> {
    Ok(running_of(db, Some(id), now)?.contains(id))
}

/// The executions, of all or only `execution`, whose agent runs a subagent
/// at `now`.
fn running_of(
    db: &Connection,
    execution: Option<&ExecutionId>,
    now: UnixTime,
) -> Result<HashSet<ExecutionId>> {
    let requests = requests(db, execution)?;
    let since = now - LOST_AFTER;
    Ok((subagents(db, execution)?.into_iter())
        .filter(|((execution, _), subagent)| {
            subagent.counts(requests.get(execution).copied(), since)
        })
        .map(|((execution, _), _)| execution)
        .collect())
}

shoal_store::stored_record! {
    /// How often a subagent started and stopped, and when it last started.
    pub SubagentRecord(StoredSubagent) in execution_subagents.record;
    schema = crate::SCHEMA;
    samples = vec![StoredSubagent { started_at: UnixTime::from_seconds(1_795_721_037), starts: 2, stops: 1 }];
}

shoal_store::stored_record! {
    /// When the proxy of an execution last passed a request of its agent's
    /// subagents.
    pub RequestRecord(StoredRequest) in execution_subagent_requests.record;
    schema = crate::SCHEMA;
    samples = vec![StoredRequest { at: UnixTime::from_seconds(1_795_721_037) }];
}

/// What a subagent's row keeps.
#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct StoredSubagent {
    started_at: UnixTime,
    starts: u32,
    stops: u32,
}

impl StoredSubagent {
    /// Whether it started more often than it stopped.
    fn runs(&self) -> bool {
        self.starts > self.stops
    }

    /// It, with every start stopped.
    fn stopped(self) -> Self {
        Self {
            stops: self.starts,
            ..self
        }
    }

    /// Whether it counts as running at a time [`LOST_AFTER`] after `since`:
    /// unless the proxy has passed none of its agent's subagents' requests,
    /// once `last_request`, it started or one passed since.
    fn counts(&self, last_request: Option<UnixTime>, since: UnixTime) -> bool {
        self.runs() && last_request.is_none_or(|request| self.started_at.max(request) > since)
    }
}

/// What a request's row keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredRequest {
    at: UnixTime,
}

/// The subagent `agent_id` of `execution`, if it is recorded.
fn subagent(
    db: &Connection,
    execution: &ExecutionId,
    agent_id: &str,
) -> Result<Option<StoredSubagent>> {
    let record = db
        .query_row(
            "SELECT record FROM execution_subagents WHERE execution_id=?1 AND agent_id=?2",
            params![execution, agent_id],
            |row| row.get::<_, Json<SubagentRecord>>(0),
        )
        .optional()?;
    Ok(record.map(Json::into_inner))
}

/// The recorded subagents, of every execution or only `execution`, by
/// execution and subagent ID.
fn subagents(
    db: &Connection,
    execution: Option<&ExecutionId>,
) -> Result<Vec<((ExecutionId, String), StoredSubagent)>> {
    let mut statement = db.prepare_cached(
        "SELECT execution_id,agent_id,record FROM execution_subagents
         WHERE ?1 IS NULL OR execution_id=?1",
    )?;
    let rows = statement.query_map([execution], |row| {
        let record: Json<SubagentRecord> = row.get(2)?;
        Ok(((row.get(0)?, row.get(1)?), record.into_inner()))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// When the proxy last passed a request of each execution's subagents, of
/// every execution or only `execution`.
fn requests(
    db: &Connection,
    execution: Option<&ExecutionId>,
) -> Result<HashMap<ExecutionId, UnixTime>> {
    let mut statement = db.prepare_cached(
        "SELECT execution_id,record FROM execution_subagent_requests
         WHERE ?1 IS NULL OR execution_id=?1",
    )?;
    let rows = statement.query_map([execution], |row| {
        let record: Json<RequestRecord> = row.get(1)?;
        Ok((row.get(0)?, record.into_inner().at))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
