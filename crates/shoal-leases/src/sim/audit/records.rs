//! The rows of `simulator_clean_requests`: a clean request's ID, workspace
//! and status in columns, which queries read, and its other fields in its
//! record.
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_store::Write;
use shoal_store::records::Json;
use shoal_store::transitions::Transition;

use super::{AuditEntry, CleanAction, CleanRequest, CleanRequestStatus, EvictedDevice, SimRequest};
use crate::time::UnixTime;

const COLUMNS: &str = "id,request_id,workspace_id,status,record";

shoal_store::lifecycle! {
    /// Where a clean request stands. A new request is recorded `requested`.
    pub CleanRequestLifecycle(CleanRequestStatus) in simulator_clean_requests.status
        by request_id: String {
        Requested => Acquired, Busy, Failed, Interrupted;
        Busy => Requested;
    }
    schema = crate::SCHEMA;
}

shoal_store::stored_record! {
    /// A clean request, as its row keeps it beside its ID, workspace and
    /// status.
    CleanRequestRecord(Record) in simulator_clean_requests.record;
    schema = crate::SCHEMA;
    samples = tests::records();
}

/// A clean request's fields that its columns do not hold.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Record {
    workspace_name: SpaceName,
    repository_id: RepositoryId,
    execution_id: Option<ExecutionId>,
    requested_at: UnixTime,
    updated_at: UnixTime,
    attempts: u64,
    request: Request,
    action: Option<CleanAction>,
    simulator_id: Option<String>,
    udid: Option<String>,
    apps_removed: Option<usize>,
    erase_completed: bool,
    evicted: Vec<EvictedDevice>,
    error: Option<String>,
}

/// What a clean request asked for, without the ID its column holds.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Request {
    clean: bool,
    name: String,
    profile: Option<String>,
    device: Option<String>,
    runtime: Option<String>,
    reason: Option<String>,
    #[serde(default)]
    queue: bool,
}

/// The clean request recorded under `request_id`, if any.
pub(super) fn find(db: &Connection, request_id: &str) -> Result<Option<CleanRequest>> {
    let found = db
        .query_row(
            &format!("SELECT {COLUMNS} FROM simulator_clean_requests WHERE request_id=?1"),
            [request_id],
            |row| Ok(entry(row)),
        )
        .optional()?;
    found
        .transpose()
        .map(|entry| entry.map(|entry| entry.request))
}

/// Up to `limit` clean requests before `before`, of `owner` or of every
/// workspace, newest first.
pub(super) fn history(
    db: &Connection,
    owner: Option<&SpaceId>,
    limit: u32,
    before: Option<i64>,
) -> Result<Vec<AuditEntry>> {
    let mut statement = db.prepare(&format!(
        "SELECT {COLUMNS} FROM simulator_clean_requests
            WHERE (?1 IS NULL OR workspace_id=?1) AND (?2 IS NULL OR id<?2)
            ORDER BY id DESC LIMIT ?3"
    ))?;
    let entries = statement.query_map(params![owner, before, limit], |row| Ok(entry(row)))?;
    entries.map(|entry| entry?).collect()
}

/// The history entry that `row`, of [`COLUMNS`], holds.
fn entry(row: &Row<'_>) -> Result<AuditEntry> {
    let id: i64 = row.get(0)?;
    decoded(id, row).with_context(|| format!("decode clean request {id}"))
}

fn decoded(id: i64, row: &Row<'_>) -> Result<AuditEntry> {
    let record = row.get::<_, Json<CleanRequestRecord>>(4)?.into_inner();
    let Request {
        clean,
        name,
        profile,
        device,
        runtime,
        reason,
        queue,
    } = record.request;
    let request = CleanRequest {
        workspace_id: row.get(2)?,
        workspace_name: record.workspace_name,
        repository_id: record.repository_id,
        execution_id: record.execution_id,
        requested_at: record.requested_at,
        updated_at: record.updated_at,
        attempts: record.attempts,
        request: SimRequest {
            request_id: row.get(1)?,
            clean,
            name,
            profile,
            device,
            runtime,
            reason,
            queue,
        },
        status: row.get(3)?,
        action: record.action,
        simulator_id: record.simulator_id,
        udid: record.udid,
        apps_removed: record.apps_removed,
        erase_completed: record.erase_completed,
        evicted: record.evicted,
        error: record.error,
    };
    Ok(AuditEntry { id, request })
}

/// Record the new clean request `audit`, or begin its request's next
/// attempt when an earlier attempt left it busy, returning what it records.
/// An attempt that ended any other way, or one in progress, needs a new
/// request ID.
pub fn begin(db: &Write<'_>, audit: CleanRequest) -> Result<CleanRequest> {
    let id = &audit.request.request_id;
    let Some(mut recorded) = find(db, id)? else {
        insert(db, &audit)?;
        return Ok(audit);
    };
    ensure!(
        recorded.workspace_id == audit.workspace_id
            && recorded.execution_id == audit.execution_id
            && recorded.request == audit.request,
        "clean request ID already belongs to a different request"
    );
    let (busy, requested) = (CleanRequestStatus::Busy, CleanRequestStatus::Requested);
    match CleanRequestLifecycle::transition(db, id, &[busy], requested)? {
        Transition::Moved => {}
        Transition::Stale(status) => bail!(
            "clean request is {status}; inspect its history before retrying with a new request ID"
        ),
        Transition::Gone => bail!("clean request {id} is no longer recorded"),
    }
    recorded.status = requested;
    recorded.updated_at = audit.updated_at;
    recorded.attempts += 1;
    recorded.error = None;
    write_record(db, &recorded)?;
    Ok(recorded)
}

/// Record what the attempt in progress of `audit` did so far, or how it
/// ended, as its status says. Refuses a request no longer in progress.
pub fn record(db: &Write<'_>, audit: &CleanRequest) -> Result<()> {
    let id = &audit.request.request_id;
    let requested = CleanRequestStatus::Requested;
    match CleanRequestLifecycle::transition(db, id, &[requested], audit.status)? {
        Transition::Moved => write_record(db, audit),
        Transition::Stale(status) => {
            bail!("clean request {id} is {status}, no longer in progress")
        }
        Transition::Gone => bail!("clean request {id} is no longer recorded"),
    }
}

/// Record the new clean request `audit` with its status.
pub fn insert(db: &Write<'_>, audit: &CleanRequest) -> Result<()> {
    db.execute(
        "INSERT INTO simulator_clean_requests(request_id,workspace_id,status,record)
            VALUES (?1,?2,?3,?4)",
        params![
            audit.request.request_id,
            audit.workspace_id,
            audit.status,
            stored(audit),
        ],
    )?;
    Ok(())
}

/// Write the record of `audit`, whose status its lifecycle moves.
fn write_record(db: &Write<'_>, audit: &CleanRequest) -> Result<()> {
    db.execute(
        "UPDATE simulator_clean_requests SET record=?2 WHERE request_id=?1",
        params![audit.request.request_id, stored(audit)],
    )?;
    Ok(())
}

/// The record of `audit`: its fields that its columns do not hold.
fn stored(audit: &CleanRequest) -> Json<CleanRequestRecord> {
    let CleanRequest {
        workspace_id: _,
        workspace_name,
        repository_id,
        execution_id,
        requested_at,
        updated_at,
        attempts,
        request,
        status: _,
        action,
        simulator_id,
        udid,
        apps_removed,
        erase_completed,
        evicted,
        error,
    } = audit.clone();
    let SimRequest {
        request_id: _,
        clean,
        name,
        profile,
        device,
        runtime,
        reason,
        queue,
    } = request;
    Json::new(Record {
        workspace_name,
        repository_id,
        execution_id,
        requested_at,
        updated_at,
        attempts,
        request: Request {
            clean,
            name,
            profile,
            device,
            runtime,
            reason,
            queue,
        },
        action,
        simulator_id,
        udid,
        apps_removed,
        erase_completed,
        evicted,
        error,
    })
}

/// Mark the clean requests a stopped daemon left in progress as
/// interrupted.
pub fn interrupt(tx: &Write<'_>) -> Result<()> {
    let requested = CleanRequestStatus::Requested;
    let mut statement =
        tx.prepare("SELECT request_id FROM simulator_clean_requests WHERE status=?1")?;
    let ids = statement.query_map([requested], |row| row.get::<_, String>(0))?;
    for id in ids.collect::<rusqlite::Result<Vec<_>>>()? {
        let interrupted = CleanRequestStatus::Interrupted;
        match CleanRequestLifecycle::transition(tx, &id, &[requested], interrupted)? {
            // This transaction read it in progress, so nothing else moved it.
            Transition::Moved | Transition::Stale(_) | Transition::Gone => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
