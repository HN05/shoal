//! Durable terminal cleanup requests, committed before a demo record disappears.

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::origins::StoredOrigin;
use shoal_store::{Key, State, Write};

use crate::daemon::Records;
use shoal_terminal::sessions::{Origin, Owner};

shoal_store::stored_record! {
    /// A queued close of a session: the place it closes, and what that
    /// session must still be owned by.
    pub(crate) CloseKind(StoredClose) kind session_cleanup {
        fn key(close: &StoredClose) -> Key {
            Key::new(close.id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = CloseWriter;
    samples = tests::closes();
}

/// A queued close's record.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredClose {
    id: String,
    owner: StoredOwner,
    origin: StoredOrigin,
}

/// What a close's record keeps of its [`Owner`].
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StoredOwner {
    Space(SpaceId),
    Demo(String),
}

impl StoredOwner {
    fn of(owner: &Owner) -> Self {
        match owner.clone() {
            Owner::Space(space) => Self::Space(space),
            Owner::Demo(launch) => Self::Demo(launch),
        }
    }

    fn owner(self) -> Owner {
        match self {
            Self::Space(space) => Owner::Space(space),
            Self::Demo(launch) => Owner::Demo(launch),
        }
    }
}

pub struct Close {
    pub id: String,
    pub place: Origin,
    pub owner: Owner,
}

/// Queue only hosts that supply session cleanup. The unique launch ID binds
/// retries to this demo even if its host has since reused the session's name.
pub fn record_demo(
    tx: &Write<'_>,
    records: &dyn Records,
    execution: &ExecutionId,
    hosts: &[shoal_terminal::sessions::HostName],
) -> Result<Option<String>> {
    let Some(launch) = records.demos().demo_launch(&tx.state(), execution)? else {
        return Ok(None);
    };
    if !hosts.contains(&launch.origin.host) {
        return Ok(None);
    }
    if tx
        .state()
        .get::<CloseKind>(&Key::new(launch.id.as_str()))
        .is_none()
    {
        let close = StoredClose {
            id: launch.id.clone(),
            owner: StoredOwner::of(&Owner::Demo(launch.id.clone())),
            origin: StoredOrigin::of(&launch.origin),
        };
        tx.put(&CloseWriter::new(), close);
    }
    Ok(Some(launch.id))
}

/// The queued closes, or the one `id` names, by ID.
pub fn list(state: &State, id: Option<&str>) -> Vec<Close> {
    (state.all::<CloseKind>())
        .filter(|close| id.is_none_or(|id| close.id == id))
        .map(|close| Close {
            id: close.id.clone(),
            owner: close.owner.clone().owner(),
            place: close.origin.clone().origin(),
        })
        .collect()
}

pub fn forget(tx: &Write<'_>, id: &str) {
    tx.remove(&CloseWriter::new(), &Key::new(id));
}

#[cfg(test)]
mod tests;
