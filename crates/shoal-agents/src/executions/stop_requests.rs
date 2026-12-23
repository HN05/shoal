//! The stop the daemon asked of an execution, recorded with its stopping
//! phase so that a daemon restart reads it, and kept until the execution's
//! record goes.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::stops::{HandoverHold, Save, StopRequest};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent_ends::EndCause;
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};

use crate::kind_references::{self, OfExecution};

shoal_store::stored_record! {
    /// Why the daemon asked an execution to stop, and what the stop saves.
    pub(crate) StopRequestKind(StoredStopRequest) kind execution_stop_requests {
        const REFERENCES: &'static [Reference<StoredStopRequest>] =
            &[kind_references::execution()];

        fn key(request: &StoredStopRequest) -> Key {
            Key::new(request.execution_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = StopRequestWriter;
    samples = tests::samples();
}

/// A stop request's record: its execution and its [`StopRequest`].
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredStopRequest {
    execution_id: ExecutionId,
    cause: EndCause,
    save: StoredSave,
    /// The stop runs within a hold of the conversions' hand-overs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    handovers_held: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keeps_place: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    announced: bool,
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

impl OfExecution for StoredStopRequest {
    fn execution_id(&self) -> &ExecutionId {
        &self.execution_id
    }
}

impl StoredStopRequest {
    fn of(execution_id: &ExecutionId, request: &StopRequest) -> Self {
        let StopRequest {
            cause,
            save,
            handovers,
            keeps_place,
            announced,
        } = request.clone();
        let save = match save {
            Save::Nothing => StoredSave::Nothing,
            Save::Everything => StoredSave::Everything,
            Save::RemovedAgents => StoredSave::RemovedAgents,
            Save::Shutdown => StoredSave::Shutdown,
        };
        Self {
            execution_id: execution_id.clone(),
            cause,
            save,
            handovers_held: handovers == HandoverHold::Held,
            keeps_place,
            announced,
        }
    }

    fn request(&self) -> StopRequest {
        let save = match self.save {
            StoredSave::Nothing => Save::Nothing,
            StoredSave::Everything => Save::Everything,
            StoredSave::RemovedAgents => Save::RemovedAgents,
            StoredSave::Shutdown => Save::Shutdown,
        };
        StopRequest {
            cause: self.cause.clone(),
            save,
            handovers: match self.handovers_held {
                true => HandoverHold::Held,
                false => HandoverHold::Free,
            },
            keeps_place: self.keeps_place,
            announced: self.announced,
        }
    }
}

/// Record `request` as the stop asked of execution `id`, replacing an
/// earlier one.
pub(super) fn put(tx: &Write<'_>, id: &ExecutionId, request: &StopRequest) {
    tx.put(
        &StopRequestWriter::new(),
        StoredStopRequest::of(id, request),
    );
}

/// The stop the daemon asked of execution `id`, if it asked one.
pub fn get(state: &State, id: &ExecutionId) -> Option<StopRequest> {
    let request = state.get::<StopRequestKind>(&Key::new(id.as_str()))?;
    Some(request.request())
}

#[cfg(test)]
mod tests;
