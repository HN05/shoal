//! The stop the daemon asked of an execution, recorded with its stopping
//! phase so that a daemon restart reads it, and kept until the execution's
//! record goes.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::stops::{HandoverHold, Save, StopRequest};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent_ends::EndCause;
use shoal_store::Write;
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// Why the daemon asked an execution to stop, and what the stop saves.
    pub StopRequestRecord(StoredStopRequest) in execution_stop_requests.record;
    schema = crate::SCHEMA;
    samples = tests::samples();
}

/// What a stop request's row keeps of its [`StopRequest`].
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredStopRequest {
    cause: EndCause,
    save: StoredSave,
    /// The stop runs within a hold of the conversions' hand-overs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    handovers_held: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keeps_place: bool,
}

/// What a stop saves for `shoal resume`, as [`Save`] names it.
#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum StoredSave {
    Nothing,
    Everything,
    RemovedAgents,
    Shutdown,
}

impl StoredStopRequest {
    fn of(request: &StopRequest) -> Json<StopRequestRecord> {
        let StopRequest {
            cause,
            save,
            handovers,
            keeps_place,
        } = request.clone();
        let save = match save {
            Save::Nothing => StoredSave::Nothing,
            Save::Everything => StoredSave::Everything,
            Save::RemovedAgents => StoredSave::RemovedAgents,
            Save::Shutdown => StoredSave::Shutdown,
        };
        Json::new(Self {
            cause,
            save,
            handovers_held: handovers == HandoverHold::Held,
            keeps_place,
        })
    }

    fn request(self) -> StopRequest {
        let Self {
            cause,
            save,
            handovers_held,
            keeps_place,
        } = self;
        let save = match save {
            StoredSave::Nothing => Save::Nothing,
            StoredSave::Everything => Save::Everything,
            StoredSave::RemovedAgents => Save::RemovedAgents,
            StoredSave::Shutdown => Save::Shutdown,
        };
        StopRequest {
            cause,
            save,
            handovers: match handovers_held {
                true => HandoverHold::Held,
                false => HandoverHold::Free,
            },
            keeps_place,
        }
    }
}

/// Record `request` as the stop asked of execution `id`, replacing an
/// earlier one.
pub(super) fn put(tx: &Write<'_>, id: &ExecutionId, request: &StopRequest) -> Result<()> {
    tx.execute(
        "INSERT INTO execution_stop_requests(execution_id,record) VALUES (?1,?2)
            ON CONFLICT(execution_id) DO UPDATE SET record=excluded.record",
        params![id, StoredStopRequest::of(request)],
    )?;
    Ok(())
}

/// The stop the daemon asked of execution `id`, if it asked one.
pub fn get(db: &Connection, id: &ExecutionId) -> Result<Option<StopRequest>> {
    let record = db
        .query_row(
            "SELECT record FROM execution_stop_requests WHERE execution_id=?1",
            [id],
            |row| row.get::<_, Json<StopRequestRecord>>(0),
        )
        .optional()?;
    Ok(record.map(|record| record.into_inner().request()))
}

#[cfg(test)]
mod tests;
