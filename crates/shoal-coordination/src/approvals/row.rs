//! A request's row of `access_requests`: the columns that queries read,
//! and the record that holds the rest of the request.
use anyhow::{Context, Result, bail};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{approvals::GateState, config::repo::Lifetime, space_names::SpaceName};
use shoal_store::Write;
use shoal_store::records::Json;

use super::{ApprovalRequest, DecisionStatus, GateStep, Specification, Target};
use crate::{forge::items::reference::ItemRef, item_numbers::ItemNumber, time::UnixTime};

/// The query of the stored requests that `$filter` keeps, which [`read`]
/// reads: each request's columns, and whether the space of a request its
/// repository owns is gone, which only a proposed issue outlives.
macro_rules! select {
    ($($filter:literal)?) => {
        concat!(
            "SELECT id,space_id,proposer_id,repository_id,target_key,name,status,decider,record,
                active,space_number,number,
                repository_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM spaces
                    WHERE spaces.number=access_requests.space_number) AS space_removed
            FROM access_requests "$(, $filter)?
        )
    };
}
pub(super) use select;

/// A stored request's row, before its record is decoded.
pub struct Row {
    key: String,
    space_id: Option<SpaceId>,
    proposer_id: Option<SpaceId>,
    repository_id: Option<shoal_ids::repository_ids::RepositoryId>,
    target: Target,
    name: String,
    status: DecisionStatus,
    /// None for the user, whom space 0 stands for in the column.
    decider: Option<SpaceId>,
    record: String,
    active: bool,
    number: ItemNumber,
    space_removed: bool,
}

pub fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        key: row.get("id")?,
        space_id: row.get("space_id")?,
        proposer_id: row.get("proposer_id")?,
        repository_id: row.get("repository_id")?,
        target: row.get("target_key")?,
        name: row.get("name")?,
        status: row.get("status")?,
        decider: row.get::<_, SpaceId>("decider")?.unless_root(),
        record: row.get("record")?,
        active: row.get("active")?,
        number: ItemNumber {
            space: row.get("space_number")?,
            item: row.get("number")?,
        },
        space_removed: row.get("space_removed")?,
    })
}

shoal_store::lifecycle! {
    /// Where a request stands. A decided or retired one never waits again;
    /// a decided one is outdated once the commit it binds moves on.
    pub RequestLifecycle(DecisionStatus) in access_requests.status by id: String {
        Pending => Approved, Denied, Outdated, Withdrawn;
        Approved => Outdated;
        Denied => Outdated;
    }
}

shoal_store::stored_record! {
    /// What an approval request's row keeps beside its columns.
    RequestRecord(Record) in access_requests.record;
    samples = tests::records();
}

/// What a request's record holds: each field no column of its row holds.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Record {
    space: Option<SpaceName>,
    specification: Specification,
    lifetime: Lifetime,
    reason: String,
    created_at: UnixTime,
    decided_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    routed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<ItemRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    operation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gate: Option<StoredGate>,
}

/// The gate's step as a request's record keeps it: its state, and what
/// the step says beside it.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StoredGate {
    state: GateState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rule: Option<String>,
}

impl StoredGate {
    fn of(step: &GateStep) -> Self {
        let (error, reason, rule) = match step.clone() {
            GateStep::Deciding | GateStep::Allowed => (None, None, None),
            GateStep::Unapplied { error } => (Some(error), None, None),
            GateStep::Unjudged { reason } => (None, Some(reason), None),
            GateStep::Escalated { reason, rule } => (None, Some(reason), Some(rule)),
        };
        Self {
            state: step.state(),
            error,
            reason,
            rule,
        }
    }

    /// The step this says, refused when its state takes other details.
    fn step(self) -> Result<GateStep> {
        Ok(match self {
            Self {
                state: GateState::Deciding,
                error: None,
                reason: None,
                rule: None,
            } => GateStep::Deciding,
            Self {
                state: GateState::Allowed,
                error: None,
                reason: None,
                rule: None,
            } => GateStep::Allowed,
            Self {
                state: GateState::Unapplied,
                error: Some(error),
                reason: None,
                rule: None,
            } => GateStep::Unapplied { error },
            Self {
                state: GateState::Unjudged,
                error: None,
                reason: Some(reason),
                rule: None,
            } => GateStep::Unjudged { reason },
            Self {
                state: GateState::Escalated,
                error: None,
                reason: Some(reason),
                rule: Some(rule),
            } => GateStep::Escalated { reason, rule },
            Self { state, .. } => {
                bail!("the gate's step {state} does not take the details recorded")
            }
        })
    }
}

/// The request `row` holds.
pub fn decode(row: Row) -> Result<ApprovalRequest> {
    let number = row.number;
    let invalid = || format!("approval request {number} has an invalid record");
    let Record {
        space,
        specification,
        lifetime,
        reason,
        created_at,
        decided_at,
        routed,
        url,
        warnings,
        operation,
        gate,
    } = Json::<RequestRecord>::decode(&row.record).with_context(invalid)?;
    let gate = gate
        .map(StoredGate::step)
        .transpose()
        .with_context(invalid)?;
    Ok(ApprovalRequest {
        number,
        key: row.key,
        space_id: (row.space_id.or(row.proposer_id))
            .with_context(|| format!("approval request {number} names no space"))?,
        space,
        space_removed: row.space_removed,
        repository_id: row.repository_id,
        target: row.target,
        name: row.name,
        specification,
        lifetime,
        reason,
        status: row.status,
        created_at,
        decided_at,
        active: row.active,
        routed,
        decider: row.decider,
        url,
        warnings,
        operation,
        gate,
    })
}

/// The requests `rows` hold. A row whose record does not decode is left
/// out, so that one bad record fails no list of the others; the daemon logs
/// it as it starts.
pub fn decode_each(
    rows: impl Iterator<Item = rusqlite::Result<Row>>,
) -> Result<Vec<ApprovalRequest>> {
    let mut requests = Vec::new();
    for row in rows {
        if let Ok(request) = decode(row?) {
            requests.push(request);
        }
    }
    Ok(requests)
}

/// Why each of `rows` whose record does not decode fails, by its key.
pub fn undecodable(
    rows: impl Iterator<Item = rusqlite::Result<Row>>,
) -> Result<Vec<(String, anyhow::Error)>> {
    let mut failures = Vec::new();
    for row in rows {
        let row = row?;
        let key = row.key.clone();
        if let Err(error) = decode(row) {
            failures.push((key, error));
        }
    }
    Ok(failures)
}

/// The record of `request`: each field no column of its row holds.
fn record(request: &ApprovalRequest) -> Json<RequestRecord> {
    // Destructured whole, so that a new field is placed in a column or the
    // record.
    let ApprovalRequest {
        number: _,
        key: _,
        space_id: _,
        space,
        space_removed: _,
        repository_id: _,
        target: _,
        name: _,
        specification,
        lifetime,
        reason,
        status: _,
        created_at,
        decided_at,
        active: _,
        routed,
        decider: _,
        url,
        warnings,
        operation,
        gate,
    } = request;
    Json::new(Record {
        space: space.clone(),
        specification: specification.clone(),
        lifetime: *lifetime,
        reason: reason.clone(),
        created_at: *created_at,
        decided_at: *decided_at,
        routed: *routed,
        url: url.clone(),
        warnings: warnings.clone(),
        operation: operation.clone(),
        gate: gate.as_ref().map(StoredGate::of),
    })
}

/// Record the new `request`. One its repository owns names its space as
/// the proposer instead of the owner, so it stays when the space goes, and
/// keeps its space's number from another space.
pub fn insert(db: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
    let (owner, proposer) = match request.repository_id {
        Some(_) => (None, Some(&request.space_id)),
        None => (Some(&request.space_id), None),
    };
    db.execute(
        "INSERT INTO access_requests(id,space_id,proposer_id,repository_id,target_key,name,
                status,decider,record,active,space_number,number)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            request.key,
            owner,
            proposer,
            request.repository_id,
            request.target,
            request.name,
            request.status,
            SpaceId::or_root(request.decider.as_ref()),
            record(request),
            request.active,
            request.number.space,
            request.number.item
        ],
    )?;
    Ok(())
}

/// Store what `request` says now in place of the row under its key; its
/// owner, target, name, number and status stay. Its status moves only
/// through [`RequestLifecycle`].
pub fn write(db: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
    db.execute(
        "UPDATE access_requests SET decider=?2,record=?3,active=?4 WHERE id=?1",
        params![
            request.key,
            SpaceId::or_root(request.decider.as_ref()),
            record(request),
            request.active
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
