//! How a record keeps a place in a terminal host, as executions, owned
//! places and queued closes do.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::sessions::{HostName, Origin};

/// What a record keeps of an [`Origin`].
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredOrigin {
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
    /// The session of another host nested in the place, which the record
    /// keeps whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nested: Option<Box<Origin>>,
}

impl StoredOrigin {
    pub fn of(origin: &Origin) -> Self {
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

    pub fn origin(self) -> Origin {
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

#[cfg(test)]
mod tests;
