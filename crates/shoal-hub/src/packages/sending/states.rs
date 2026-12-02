//! What a machine records of sending each space's packages to the hub.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a machine recorded of the packages of one of its spaces.
    StateRecord(Recorded) in hub_package_states.record;
    schema = crate::SCHEMA;
    samples = vec![
        Recorded {
            sent: Some("state-1".to_owned()),
            tried_at: Some(UnixTime::from_seconds(1_700_000_000)),
            unsent_since: Some(UnixTime::from_seconds(1_700_000_060)),
        },
        Recorded::default(),
    ];
}

/// What a machine recorded of the packages of one of its spaces.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(super) struct Recorded {
    /// The state the last package that arrived holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
    /// When it last tried to send one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tried_at: Option<UnixTime>,
    /// Since when the space has changes the hub's package lacks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsent_since: Option<UnixTime>,
}

/// The state the last package of the space `id` that reached the hub
/// holds, none before one did.
pub(in crate::packages) fn sent_state(tx: &Connection, id: &SpaceId) -> Result<Option<String>> {
    Ok(load(tx, id)?.sent)
}

pub(super) fn load(tx: &Connection, id: &SpaceId) -> Result<Recorded> {
    Ok(stored(tx, id)?.unwrap_or_default())
}

pub(super) fn stored(tx: &Connection, id: &SpaceId) -> Result<Option<Recorded>> {
    let recorded: Option<Json<StateRecord>> = tx
        .query_row(
            "SELECT record FROM hub_package_states WHERE space_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(recorded.map(Json::into_inner))
}

/// Since when each space has changes the hub's package lacks, of those
/// that have.
pub(in crate::packages) fn unsent(tx: &Connection) -> Result<HashMap<SpaceId, UnixTime>> {
    Ok(unsent_of(states(tx)?))
}

/// What the machine recorded of each space.
fn states(tx: &Connection) -> Result<Vec<(SpaceId, Recorded)>> {
    let mut statement = tx.prepare("SELECT space_id, record FROM hub_package_states")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get::<_, Json<StateRecord>>(1)?.into_inner(),
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Since when each space of `states` has changes the hub's package lacks,
/// of those that have.
fn unsent_of(states: Vec<(SpaceId, Recorded)>) -> HashMap<SpaceId, UnixTime> {
    (states.into_iter())
        .filter_map(|(id, recorded)| Some((id, recorded.unsent_since?)))
        .collect()
}

/// Keep `recorded` as what this machine recorded of the space `id`.
pub(super) fn save(tx: &Write<'_>, id: &SpaceId, recorded: Recorded) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_package_states(space_id, record) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET record=excluded.record",
        params![id, Json::<StateRecord>::new(recorded)],
    )?;
    Ok(())
}

/// Record that the space `id` has had changes the hub's package lacks
/// since `since`, or none.
pub(super) fn record_unsent_since(
    tx: &Write<'_>,
    id: &SpaceId,
    since: Option<UnixTime>,
) -> Result<()> {
    let recorded = Recorded {
        unsent_since: since,
        ..load(tx, id)?
    };
    save(tx, id, recorded)
}

/// Forget what this machine sent of the spaces `ids`.
pub(super) fn forget_sent_of(tx: &Write<'_>, ids: &[SpaceId]) -> Result<()> {
    for id in ids {
        if let Some(recorded) = stored(tx, id)? {
            save(
                tx,
                id,
                Recorded {
                    sent: None,
                    ..recorded
                },
            )?;
        }
    }
    Ok(())
}

/// Record that this machine tries to send a package of the space `id` now.
pub(super) fn record_tried(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let recorded = Recorded {
        tried_at: Some(UnixTime::now()),
        ..load(tx, id)?
    };
    save(tx, id, recorded)
}

/// Record that the hub keeps a package of the space `id` that holds
/// `state`, which it has no changes past.
pub(in crate::packages) fn record_sent(tx: &Write<'_>, id: &SpaceId, state: &str) -> Result<()> {
    let recorded = Recorded {
        sent: Some(state.to_owned()),
        unsent_since: None,
        ..load(tx, id)?
    };
    save(tx, id, recorded)
}

#[cfg(test)]
mod tests;
