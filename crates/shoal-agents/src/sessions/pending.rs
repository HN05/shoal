//! Durable terminal cleanup requests, committed before a demo record disappears.
use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::daemon::Records;
use shoal_core::sessions::{HostName, Origin, Owner};

shoal_store::stored_record! {
    /// What a queued close's session must still be owned by.
    pub OwnerRecord(StoredOwner) in session_cleanup.owner;
    schema = crate::SCHEMA;
    samples = vec![StoredOwner::Space("work".into()), StoredOwner::Demo("launch-1".into())];
}

shoal_store::stored_record! {
    /// The place a queued close closes.
    pub PlaceRecord(StoredPlace) in session_cleanup.origin;
    schema = crate::SCHEMA;
    samples = tests::places();
}

/// What a close's row keeps of its [`Owner`].
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StoredOwner {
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

/// What a close's row keeps of the [`Origin`] it closes.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredPlace {
    host: HostName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    data: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    owned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nested: Option<Box<Origin>>,
}

impl StoredPlace {
    fn of(origin: &Origin) -> Self {
        let Origin {
            host,
            group,
            place,
            data,
            owned,
            instance,
            nested,
        } = origin.clone();
        Self {
            host,
            group,
            place,
            data,
            owned,
            instance,
            nested,
        }
    }

    fn origin(self) -> Origin {
        let Self {
            host,
            group,
            place,
            data,
            owned,
            instance,
            nested,
        } = self;
        Origin {
            host,
            group,
            place,
            data,
            owned,
            instance,
            nested,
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
    hosts: &[shoal_core::sessions::HostName],
) -> Result<Option<String>> {
    let Some(launch) = records.demos().demo_launch(tx, execution)? else {
        return Ok(None);
    };
    if !hosts.contains(&launch.origin.host) {
        return Ok(None);
    }
    tx.execute(
        "INSERT OR IGNORE INTO session_cleanup(id,host,name,owner,origin) VALUES (?1,?2,?3,?4,?5)",
        params![
            launch.id,
            launch.origin.host,
            launch.origin.id(),
            Json::<OwnerRecord>::new(StoredOwner::of(&Owner::Demo(launch.id.clone()))),
            Json::<PlaceRecord>::new(StoredPlace::of(&launch.origin))
        ],
    )?;
    Ok(Some(launch.id))
}

pub fn list(db: &Connection, id: Option<&str>) -> Result<Vec<Close>> {
    let mut statement = db.prepare(
        "SELECT id,host,name,owner,origin FROM session_cleanup WHERE ?1 IS NULL OR id=?1 ORDER BY id",
    )?;
    let rows = statement.query_map([id], |row| {
        Ok((
            row.get(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Json<OwnerRecord>>(3)?,
            row.get::<_, Option<Json<PlaceRecord>>>(4)?,
        ))
    })?;
    rows.map(|row| {
        let (id, host, name, owner, origin) = row?;
        // Closes queued before origins name only their host and session.
        let place = match origin {
            Some(origin) => origin.into_inner().origin(),
            None => Origin::created(host.parse()?, name),
        };
        Ok(Close {
            id,
            place,
            owner: owner.into_inner().owner(),
        })
    })
    .collect()
}

pub fn forget(db: &Write<'_>, id: &str) -> Result<()> {
    db.execute("DELETE FROM session_cleanup WHERE id=?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests;
