//! How a row keeps a `--permission` narrowing, as spaces, executions,
//! queued launches and failed launches do: each key it sets with its value,
//! none for one that narrows nothing.
use std::collections::BTreeMap;

use rusqlite::Row;
use shoal_core::config::permissions::{PermissionKey, PermissionsConfig};

use crate::records::Json;

crate::stored_record! {
    /// A `--permission` narrowing, by key.
    pub NarrowingRecord(BTreeMap<String, String>) in spaces.narrowing,
        agent_queue.narrowing, failed_launches.narrowing;
    samples = tests::narrowings();
}

/// The column of `narrowing`, none for one that narrows nothing.
pub fn narrowing_column(narrowing: &PermissionsConfig) -> Option<Json<NarrowingRecord>> {
    let set = narrowing_keys(narrowing);
    (!set.is_empty()).then(|| Json::new(set))
}

/// Each key `narrowing` sets, with its value.
pub fn narrowing_keys(narrowing: &PermissionsConfig) -> BTreeMap<String, String> {
    (PermissionKey::ALL.iter())
        .filter_map(|&key| Some((key.to_string(), narrowing.get(key)?.to_owned())))
        .collect()
}

/// The narrowing that sets each of `keys` to its value.
pub fn assigned(keys: BTreeMap<String, String>) -> anyhow::Result<PermissionsConfig> {
    let assignments: Vec<String> = (keys.into_iter())
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    PermissionsConfig::assigned(&assignments)
}

/// The narrowing `row`'s column `column` keeps; an empty one without it.
pub fn narrowing(row: &Row<'_>, column: &str) -> rusqlite::Result<PermissionsConfig> {
    let Some(stored) = row.get::<_, Option<Json<NarrowingRecord>>>(column)? else {
        return Ok(PermissionsConfig::default());
    };
    assigned(stored.into_inner()).map_err(|error| {
        let index = row.as_ref().column_index(column).unwrap_or_default();
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })
}

#[cfg(test)]
mod tests;
