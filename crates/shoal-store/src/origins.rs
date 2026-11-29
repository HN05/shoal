//! How a row keeps a place in a terminal host, as executions and owned
//! places do: its host, ID and instance in the columns `origin_host`,
//! `origin_place` and `origin_instance`, which queries match, and the rest in
//! `origin` as the JSON of a [`StoredOrigin`].
use std::collections::BTreeMap;

use rusqlite::Row;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::sessions::{HostName, Origin};

use crate::records::Json;

crate::stored_record! {
    /// A place in a terminal host, as executions and owned places keep it.
    pub OriginRecord(StoredOrigin) in executions.origin, owned_places.origin;
    samples = tests::samples();
}

/// The columns that keep a place.
pub struct OriginColumns {
    pub host: HostName,
    pub place: Option<String>,
    pub instance: Option<String>,
    pub origin: Json<OriginRecord>,
}

impl OriginColumns {
    /// The columns that keep `origin`.
    pub fn of(origin: &Origin) -> Self {
        let Origin {
            host,
            group,
            place,
            data,
            owned,
            instance,
            nested,
        } = origin;
        let stored = StoredOrigin {
            group: group.clone(),
            data: data.clone(),
            owned: *owned,
            nested: nested.clone(),
        };
        Self {
            host: *host,
            place: place.clone(),
            instance: instance.clone(),
            origin: Json::new(stored),
        }
    }
}

/// The place `row` keeps, if it keeps one.
pub fn origin(row: &Row<'_>) -> rusqlite::Result<Option<Origin>> {
    let Some(stored) = row.get::<_, Option<Json<OriginRecord>>>("origin")? else {
        return Ok(None);
    };
    let StoredOrigin {
        group,
        data,
        owned,
        nested,
    } = stored.into_inner();
    Ok(Some(Origin {
        host: row.get("origin_host")?,
        group,
        place: row.get("origin_place")?,
        data,
        owned,
        instance: row.get("origin_instance")?,
        nested,
    }))
}

/// What a row keeps as JSON of an [`Origin`].
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredOrigin {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    data: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    owned: bool,
    /// The session of another host nested in the place, which the row
    /// keeps whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nested: Option<Box<Origin>>,
}

#[cfg(test)]
mod tests;
