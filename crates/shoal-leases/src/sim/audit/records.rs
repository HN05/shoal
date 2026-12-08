//! The store's records of simulator clean requests, each numbered in the
//! order the requests arrived, which the history pages by.
use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_store::kinds::{Index, Lifecycle};
use shoal_store::{Key, State, Write};

use super::{AuditEntry, CleanAction, CleanRequest, CleanRequestStatus, EvictedDevice, SimRequest};
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A clean request, by the ID its caller gave it.
    pub(crate) CleanRequestKind(StoredRequest) kind simulator_clean_requests {
        const UNIQUE: &'static [Index<StoredRequest>] = &[BY_NUMBER];
        const INDEXES: &'static [Index<StoredRequest>] = &[BY_WORKSPACE, BY_STATUS];
        const LIFECYCLE: Option<Lifecycle<StoredRequest>> = Some(Lifecycle {
            field: "status",
            state: |request| request.status.as_str(),
            moves: &[
                (REQUESTED.as_str(), CleanRequestStatus::Acquired.as_str()),
                (REQUESTED.as_str(), CleanRequestStatus::Busy.as_str()),
                (REQUESTED.as_str(), CleanRequestStatus::Failed.as_str()),
                (REQUESTED.as_str(), CleanRequestStatus::Interrupted.as_str()),
                (CleanRequestStatus::Busy.as_str(), REQUESTED.as_str()),
            ],
        });

        fn key(request: &StoredRequest) -> Key {
            Key::new(request.request_id.as_str())
        }

        fn space(request: &StoredRequest) -> Option<SpaceId> {
            Some(request.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = CleanRequestWriter;
    samples = tests::requests();
}

const REQUESTED: CleanRequestStatus = CleanRequestStatus::Requested;

/// The request of each number, of which there is one at most.
const BY_NUMBER: Index<StoredRequest> = Index {
    name: "by_number",
    key: |request| Some(Key::new(request.id.to_string())),
};

/// The requests of each workspace.
const BY_WORKSPACE: Index<StoredRequest> = Index {
    name: "by_workspace",
    key: |request| Some(Key::new(request.workspace_id.as_str())),
};

/// The requests of each status.
const BY_STATUS: Index<StoredRequest> = Index {
    name: "by_status",
    key: |request| Some(Key::new(request.status.as_str())),
};

/// A clean request as its record keeps it.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredRequest {
    /// The order it arrived in, which no other request takes.
    id: i64,
    request_id: String,
    workspace_id: SpaceId,
    status: CleanRequestStatus,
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

/// What a clean request asked for, without the ID its record keys it by.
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

impl StoredRequest {
    /// The record of `audit`, which arrived `id`th.
    fn of(id: i64, audit: &CleanRequest) -> Self {
        let CleanRequest {
            workspace_id,
            workspace_name,
            repository_id,
            execution_id,
            requested_at,
            updated_at,
            attempts,
            request,
            status,
            action,
            simulator_id,
            udid,
            apps_removed,
            erase_completed,
            evicted,
            error,
        } = audit.clone();
        let SimRequest {
            request_id,
            clean,
            name,
            profile,
            device,
            runtime,
            reason,
            queue,
        } = request;
        Self {
            id,
            request_id,
            workspace_id,
            status,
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
        }
    }

    fn entry(&self) -> AuditEntry {
        let request = CleanRequest {
            workspace_id: self.workspace_id.clone(),
            workspace_name: self.workspace_name.clone(),
            repository_id: self.repository_id.clone(),
            execution_id: self.execution_id.clone(),
            requested_at: self.requested_at,
            updated_at: self.updated_at,
            attempts: self.attempts,
            request: SimRequest {
                request_id: self.request_id.clone(),
                clean: self.request.clean,
                name: self.request.name.clone(),
                profile: self.request.profile.clone(),
                device: self.request.device.clone(),
                runtime: self.request.runtime.clone(),
                reason: self.request.reason.clone(),
                queue: self.request.queue,
            },
            status: self.status,
            action: self.action,
            simulator_id: self.simulator_id.clone(),
            udid: self.udid.clone(),
            apps_removed: self.apps_removed,
            erase_completed: self.erase_completed,
            evicted: self.evicted.clone(),
            error: self.error.clone(),
        };
        AuditEntry {
            id: self.id,
            request,
        }
    }
}

/// The clean request recorded under `request_id`, if any.
pub(super) fn find(state: &State, request_id: &str) -> Option<CleanRequest> {
    let stored = state.get::<CleanRequestKind>(&Key::new(request_id))?;
    Some(stored.entry().request)
}

/// Up to `limit` clean requests before `before`, of `owner` or of every
/// workspace, newest first.
pub(super) fn history(
    state: &State,
    owner: Option<&SpaceId>,
    limit: u32,
    before: Option<i64>,
) -> Vec<AuditEntry> {
    let mut requests: Vec<&StoredRequest> = match owner {
        Some(owner) => {
            (state.find::<CleanRequestKind>(&BY_WORKSPACE, &Key::new(owner.as_str()))).collect()
        }
        None => state.all::<CleanRequestKind>().collect(),
    };
    requests.retain(|request| before.is_none_or(|before| request.id < before));
    requests.sort_by_key(|request| std::cmp::Reverse(request.id));
    (requests.into_iter())
        .take(limit as usize)
        .map(StoredRequest::entry)
        .collect()
}

/// Record the new clean request `audit`, or begin its request's next
/// attempt when an earlier attempt left it busy, returning what it records.
/// An attempt that ended any other way, or one in progress, needs a new
/// request ID.
pub fn begin(tx: &Write<'_>, audit: CleanRequest) -> Result<CleanRequest> {
    let id = &audit.request.request_id;
    let Some(mut recorded) = find(&tx.state(), id) else {
        insert(tx, &audit);
        return Ok(audit);
    };
    ensure!(
        recorded.workspace_id == audit.workspace_id
            && recorded.execution_id == audit.execution_id
            && recorded.request == audit.request,
        "clean request ID already belongs to a different request"
    );
    if recorded.status != CleanRequestStatus::Busy {
        bail!(
            "clean request is {}; inspect its history before retrying with a new request ID",
            recorded.status
        );
    }
    recorded.status = REQUESTED;
    recorded.updated_at = audit.updated_at;
    recorded.attempts += 1;
    recorded.error = None;
    put(tx, &recorded)?;
    Ok(recorded)
}

/// Record what the attempt in progress of `audit` did so far, or how it
/// ended, as its status says. Refuses a request no longer in progress.
pub fn record(tx: &Write<'_>, audit: &CleanRequest) -> Result<()> {
    let id = &audit.request.request_id;
    let Some(recorded) = find(&tx.state(), id) else {
        bail!("clean request {id} is no longer recorded");
    };
    if recorded.status != REQUESTED {
        bail!(
            "clean request {id} is {}, no longer in progress",
            recorded.status
        );
    }
    put(tx, audit)
}

/// Record the new clean request `audit` with its status, after every
/// request recorded before it.
pub fn insert(tx: &Write<'_>, audit: &CleanRequest) {
    let writer = CleanRequestWriter::new();
    let id = shoal_store::kind_ids::next(tx, &writer);
    tx.put(&writer, StoredRequest::of(id, audit));
}

/// Write `audit` over the record of its request, keeping its number.
fn put(tx: &Write<'_>, audit: &CleanRequest) -> Result<()> {
    let state = tx.state();
    let key = Key::new(audit.request.request_id.as_str());
    let Some(recorded) = state.get::<CleanRequestKind>(&key) else {
        bail!("clean request {key} is no longer recorded");
    };
    tx.put(
        &CleanRequestWriter::new(),
        StoredRequest::of(recorded.id, audit),
    );
    Ok(())
}

/// Mark the clean requests a stopped daemon left in progress as
/// interrupted.
pub fn interrupt(tx: &Write<'_>) -> Result<()> {
    let state = tx.state();
    let requested = Key::new(REQUESTED.as_str());
    for stored in state.find::<CleanRequestKind>(&BY_STATUS, &requested) {
        let mut audit = stored.entry().request;
        audit.status = CleanRequestStatus::Interrupted;
        tx.put(
            &CleanRequestWriter::new(),
            StoredRequest::of(stored.id, &audit),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
