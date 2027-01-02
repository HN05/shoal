use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::RestartBrief;
use shoal_store::kinds::{Index, Reference};
use shoal_store::{Key, State, Write};

use crate::execution::recovery::{Carried, SavedValue};
use crate::kind_references::{self, OfSpace};

shoal_store::stored_record! {
    pub(crate) SessionKind(StoredSession) kind agent_sessions {
        const REFERENCES: &'static [Reference<StoredSession>] = &[kind_references::space()];
        const INDEXES: &'static [Index<StoredSession>] = &[BY_SPACE];

        fn key(session: &StoredSession) -> Key {
            Key::new(session.execution_id.as_str())
        }

        fn space(session: &StoredSession) -> Option<SpaceId> {
            Some(session.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = SessionWriter;
    samples = (tests::samples().into_iter().enumerate())
        .map(|(at, details)| StoredSession {
            execution_id: format!("session-{at}").into(),
            space_id: "space".into(),
            details,
        })
        .collect();
}

const BY_SPACE: Index<StoredSession> = Index {
    name: "by_space",
    key: |session| Some(Key::new(session.space_id.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSession {
    execution_id: ExecutionId,
    space_id: SpaceId,
    #[serde(flatten)]
    details: SessionDetails,
}

impl OfSpace for StoredSession {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct SessionDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reported: Option<AgentSessionId>,
    /// Until its hooks report a session of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    carried: Option<CarriedDetails>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct CarriedDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<AgentSessionId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    moved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    copied: Option<shoal_protocol::executions::Copied>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    converted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handoff: Option<shoal_protocol::executions::HandoffBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    restart: Option<RestartBrief>,
}

impl From<Carried> for CarriedDetails {
    fn from(carried: Carried) -> Self {
        let Carried {
            session,
            moved,
            copied,
            converted,
            handoff,
            restart,
        } = carried;
        Self {
            session,
            moved,
            copied,
            converted,
            handoff,
            restart,
        }
    }
}

impl From<CarriedDetails> for Carried {
    fn from(carried: CarriedDetails) -> Self {
        let CarriedDetails {
            session,
            moved,
            copied,
            converted,
            handoff,
            restart,
        } = carried;
        Self {
            session,
            moved,
            copied,
            converted,
            handoff,
            restart,
        }
    }
}

fn read(state: &State, execution: &ExecutionId) -> Option<SessionDetails> {
    let stored = state.get::<SessionKind>(&Key::new(execution.as_str()));
    stored.map(|stored| stored.details.clone())
}

fn write(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    details: SessionDetails,
) -> Result<()> {
    if !shoal_store::spaces::exists(&tx.state(), space) {
        return Ok(());
    }
    let session = StoredSession {
        execution_id: execution.clone(),
        space_id: space.clone(),
        details,
    };
    tx.put(&SessionWriter::new(), session);
    Ok(())
}

pub fn report(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    session: &AgentSessionId,
) -> Result<bool> {
    let details = read(&tx.state(), execution).unwrap_or_default();
    if details.reported.as_ref() == Some(session) {
        return Ok(false);
    }
    let details = SessionDetails {
        reported: Some(session.clone()),
        ..details
    };
    write(tx, (space, execution), details)?;
    Ok(true)
}

pub fn carry(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    carried: Carried,
) -> Result<()> {
    let details = read(&tx.state(), execution).unwrap_or_default();
    let carried = Some(carried.into());
    write(
        tx,
        (space, execution),
        SessionDetails { carried, ..details },
    )
}

pub fn starts_fresh(brief: Option<&RestartBrief>) -> bool {
    brief.is_some_and(|brief| brief.fresh)
}

/// An agent that `reports` its session still has to take its restart's brief
/// until then. Any other took it as it started, since no report would ever
/// say so.
pub fn carry_restored(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    restored_from: &[ExecutionId],
    reports: bool,
) -> Result<()> {
    for restored in restored_from {
        let Some(entry) = super::rows::of_execution_in(&tx.state(), space, restored) else {
            continue;
        };
        let carried = match entry.value {
            SavedValue::Stopped(record) => Carried::of_record(&record),
            SavedValue::LastSession(last) => Carried::of_last_session(&last),
            SavedValue::Command(_) => continue,
        };
        let carried = Carried {
            restart: carried.restart.filter(|_| reports),
            ..carried
        };
        return carry(tx, (space, execution), carried);
    }
    Ok(())
}

/// Prefers the session the agent's hooks reported over what it carries from the
/// saved agent it restored.
pub fn continued(state: &State, execution: &ExecutionId) -> Carried {
    let Some(details) = read(state, execution) else {
        return Carried::default();
    };
    match details.reported {
        Some(session) => Carried {
            session: Some(session),
            ..Carried::default()
        },
        None => details.carried.map(Carried::from).unwrap_or_default(),
    }
}

pub fn of_space(state: &State, space: &SpaceId) -> Vec<AgentSessionId> {
    (state.find::<SessionKind>(&BY_SPACE, &Key::new(space.as_str())))
        .filter_map(|stored| continued(state, &stored.execution_id).session)
        .collect()
}

pub fn forget_space(tx: &Write<'_>, space: &SpaceId) {
    let state = tx.state();
    for stored in state.find::<SessionKind>(&BY_SPACE, &Key::new(space.as_str())) {
        tx.remove(
            &SessionWriter::new(),
            &Key::new(stored.execution_id.as_str()),
        );
    }
}

pub fn forget(tx: &Write<'_>, execution: &ExecutionId) {
    tx.remove(&SessionWriter::new(), &Key::new(execution.as_str()));
}

#[cfg(test)]
mod tests;
