//! The records of `saved_work`: one per stopped agent, last session or
//! stopped command, and the reads other subsystems reach through their
//! interfaces. Its submodules hold the writers, which return the agents'
//! follow-ups.
use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Result, ensure};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::permissions::PermissionsConfig;
use shoal_protocol::executions::{Restorer, Stage};
use shoal_store::among::Among;
use shoal_store::kinds::{Index, Lifecycle, Reference};
use shoal_store::{Key, Read, State, Write, exists};

use super::stored::{AgentDetails, SavedDetails};
use crate::execution::recovery::{SavedEntry, SavedStage, SavedValue};
use crate::kind_references::{self, OfSpace};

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

shoal_store::stored_record! {
    /// What an execution saved for `shoal resume`: a stopped agent, a last
    /// session or a stopped command. It goes with its space, and the
    /// release of the claim that restores it clears that claim.
    pub(crate) SavedWorkKind(StoredSaved) kind saved_work {
        const REFERENCES: &'static [Reference<StoredSaved>] = &[kind_references::space(), CLAIM];
        const INDEXES: &'static [Index<StoredSaved>] = &[BY_SPACE];
        const LIFECYCLE: Option<Lifecycle<StoredSaved>> = Some(Lifecycle {
            field: "stage",
            state: |saved| saved.stage.as_str(),
            moves: &[
                (SavedStage::Stopping.as_str(), SavedStage::Stopped.as_str()),
                (SavedStage::Stopping.as_str(), SavedStage::LastSession.as_str()),
                (SavedStage::Stopped.as_str(), SavedStage::LastSession.as_str()),
            ],
        });

        fn key(saved: &StoredSaved) -> Key {
            Key::new(saved.execution_id.as_str())
        }

        fn space(saved: &StoredSaved) -> Option<SpaceId> {
            Some(saved.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = SavedWriter;
    samples = tests::samples();
}

/// The release of the claim that restores what was saved clears it.
const CLAIM: Reference<StoredSaved> = Reference::table_cleared(
    "claim",
    ("claims", "id"),
    |saved| {
        saved
            .claim
            .map(|claim| Key::new(i64::from(claim).to_string()))
    },
    |saved| StoredSaved {
        claim: None,
        ..saved.clone()
    },
);

/// What each space saved.
const BY_SPACE: Index<StoredSaved> = Index {
    name: "by_space",
    key: |saved| Some(Key::new(saved.space_id.as_str())),
};

/// What an execution saved, with its stage, who restores it and the claim
/// of this daemon run that does.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSaved {
    execution_id: ExecutionId,
    space_id: SpaceId,
    stage: SavedStage,
    restorer: Restorer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claim: Option<ClaimId>,
    #[serde(flatten)]
    details: SavedDetails,
}

impl OfSpace for StoredSaved {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

impl StoredSaved {
    /// What `execution` saved in `space` at `stage`, unclaimed.
    fn new(
        (space, execution): (&SpaceId, &ExecutionId),
        stage: SavedStage,
        restorer: Restorer,
        details: SavedDetails,
    ) -> Self {
        Self {
            execution_id: execution.clone(),
            space_id: space.clone(),
            stage,
            restorer,
            claim: None,
            details,
        }
    }

    /// The claim that restores it.
    fn claim(&self) -> Option<ClaimId> {
        self.claim
    }

    /// It as other code reads it.
    fn entry(&self) -> SavedEntry {
        let execution = self.execution_id.clone();
        let saved_at = self.details.saved_at();
        let value = match (&self.details, self.stage) {
            (SavedDetails::Command { argv, .. }, _) => SavedValue::Command(argv.clone()),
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

/// The stop's stage a stopped agent saved at `stage` records.
fn stop_stage(stage: SavedStage) -> Stage {
    match stage {
        SavedStage::Stopping => Stage::Stopping,
        _ => Stage::Stopped,
    }
}

/// The stage of a stopped agent whose record says `stage`.
fn saved_stage(stage: Option<Stage>) -> SavedStage {
    match stage {
        Some(Stage::Stopping) => SavedStage::Stopping,
        Some(Stage::Stopped) | None => SavedStage::Stopped,
    }
}

/// Stopped agents before last sessions before stopped commands, each by
/// execution.
fn order(saved: &StoredSaved) -> (u8, &str) {
    let group = match saved.stage {
        SavedStage::Stopping | SavedStage::Stopped => 0,
        SavedStage::LastSession => 1,
        SavedStage::Command => 2,
    };
    (group, saved.execution_id.as_str())
}

/// What `execution` saved.
fn read<'s>(state: &'s State, execution: &ExecutionId) -> Option<&'s StoredSaved> {
    state.get::<SavedWorkKind>(&Key::new(execution.as_str()))
}

/// What the space `space` saved, in [`order`].
fn of_space_records<'s>(state: &'s State, space: &SpaceId) -> Vec<&'s StoredSaved> {
    let mut saved: Vec<_> =
        (state.find::<SavedWorkKind>(&BY_SPACE, &Key::new(space.as_str()))).collect();
    saved.sort_by(|a, b| order(a).cmp(&order(b)));
    saved
}

/// The executions in a connected phase whose agent a stop saved before its
/// wrapper paused it, with their spaces.
pub fn pausing(db: &Read<'_>) -> Result<HashMap<ExecutionId, SpaceId>> {
    let stopping: Vec<_> = (db.state().all::<SavedWorkKind>())
        .filter(|saved| saved.stage == SavedStage::Stopping)
        .collect();
    let connected = connected_executions(db, stopping.iter().map(|saved| &saved.execution_id))?;
    Ok((stopping.into_iter())
        .filter(|saved| connected.contains(&saved.execution_id))
        .map(|saved| (saved.execution_id.clone(), saved.space_id.clone()))
        .collect())
}

/// Those of `executions` in a connected phase.
fn connected_executions<'e>(
    db: &Connection,
    executions: impl Iterator<Item = &'e ExecutionId>,
) -> Result<HashSet<ExecutionId>> {
    let ids: Vec<&str> = executions.map(ExecutionId::as_str).collect();
    let ids = serde_json::Value::from(ids).to_string();
    let mut statement = db.prepare_cached(
        "SELECT id FROM executions WHERE state<>?1 AND id IN (SELECT value FROM json_each(?2))",
    )?;
    let rows = statement.query_map(params![crate::state::ExecutionState::Unknown, ids], |row| {
        row.get(0)
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What the space saved: its stopped agents, then its last sessions, then
/// its stopped commands.
pub fn of_space(state: &State, space: &SpaceId) -> Vec<SavedEntry> {
    (of_space_records(state, space).into_iter())
        .map(StoredSaved::entry)
        .collect()
}

/// What each space `among` covers that saved anything saved, as
/// [`of_space`] lists it.
pub fn of_spaces(state: &State, among: &Among) -> HashMap<SpaceId, Vec<SavedEntry>> {
    (among.ids().iter())
        .map(|space| (space.clone(), of_space(state, space)))
        .filter(|(_, saved)| !saved.is_empty())
        .collect()
}

/// What each space that saved anything saved, as [`of_space`] lists it.
pub fn by_space(state: &State) -> HashMap<SpaceId, Vec<SavedEntry>> {
    let spaces: HashSet<&SpaceId> = (state.all::<SavedWorkKind>())
        .map(|saved| &saved.space_id)
        .collect();
    (spaces.into_iter())
        .map(|space| (space.clone(), of_space(state, space)))
        .collect()
}

/// What `execution` saved, in the space it saved it in.
pub fn of_execution(state: &State, execution: &ExecutionId) -> Option<(SpaceId, SavedEntry)> {
    read(state, execution).map(|saved| (saved.space_id.clone(), saved.entry()))
}

/// What `execution` saved in `space`; none for what it saved in another.
pub fn of_execution_in(
    state: &State,
    space: &SpaceId,
    execution: &ExecutionId,
) -> Option<SavedEntry> {
    let saved = read(state, execution).filter(|saved| saved.space_id == *space);
    saved.map(StoredSaved::entry)
}

/// Those of `executions` that saved something in `space`, so a request
/// that names its space acts on no other's.
fn executions_in(state: &State, space: &SpaceId, executions: &[ExecutionId]) -> Vec<ExecutionId> {
    (executions.iter())
        .filter(|execution| read(state, execution).is_some_and(|saved| saved.space_id == *space))
        .cloned()
        .collect()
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
    db: &Read<'_>,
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
        let Some(saved) = read(db.state(), execution).filter(|saved| saved.space_id == *space)
        else {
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

/// The variables each of the space's agents that the agent queue restores
/// starts with, by execution.
pub fn restore_requests(
    state: &State,
    space: &SpaceId,
) -> Vec<(ExecutionId, BTreeMap<String, String>)> {
    (of_space_records(state, space).into_iter())
        .filter(|saved| saved.restorer == Restorer::Queue)
        .filter_map(|saved| {
            Some((
                saved.execution_id.clone(),
                saved.agent()?.environment.clone(),
            ))
        })
        .collect()
}

/// Keep `saved` in place of whatever its execution saved before, at any
/// stage.
fn replace(tx: &Write<'_>, saved: StoredSaved) {
    let writer = SavedWriter::new();
    tx.remove(&writer, &Key::new(saved.execution_id.as_str()));
    tx.put(&writer, saved);
}

/// Keep `saved` in place of what its execution saved, whose stage may
/// move only as the kind's lifecycle allows.
fn update(tx: &Write<'_>, saved: StoredSaved) {
    tx.put(&SavedWriter::new(), saved);
}

/// Forget what `execution` saved, returning whether it saved anything.
fn remove(tx: &Write<'_>, execution: &ExecutionId) -> bool {
    tx.remove(&SavedWriter::new(), &Key::new(execution.as_str()))
}

fn space_exists(db: &Connection, space: &SpaceId) -> Result<bool> {
    exists(db, "SELECT 1 FROM spaces WHERE id=?1", [space])
}

#[cfg(test)]
pub(crate) mod tests;
