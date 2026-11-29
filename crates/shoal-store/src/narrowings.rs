//! How a row keeps a `--permission` narrowing, as spaces, executions,
//! queued launches and failed launches do: each key it sets with its value,
//! none for one that narrows nothing.
use std::collections::BTreeMap;

use rusqlite::Row;
use shoal_core::config::permissions::{PermissionKey, PermissionsConfig};

use crate::records::Json;

crate::stored_record! {
    /// A `--permission` narrowing, by key.
    pub NarrowingRecord(BTreeMap<String, String>) in spaces.narrowing, executions.narrowing,
        agent_queue.narrowing, failed_launches.narrowing;
    samples = tests::narrowings();
}

/// The column of `narrowing`, none for one that narrows nothing.
pub fn narrowing_column(narrowing: &PermissionsConfig) -> Option<Json<NarrowingRecord>> {
    let set = (PermissionKey::ALL.iter())
        .filter_map(|&key| Some((key.to_string(), narrowing.get(key)?.to_owned())));
    let set: BTreeMap<_, _> = set.collect();
    (!set.is_empty()).then(|| Json::new(set))
}

/// The narrowing `row`'s column `column` keeps; an empty one without it.
pub fn narrowing(row: &Row<'_>, column: &str) -> rusqlite::Result<PermissionsConfig> {
    let Some(stored) = row.get::<_, Option<Json<NarrowingRecord>>>(column)? else {
        return Ok(PermissionsConfig::default());
    };
    let assignments: Vec<String> = (stored.into_inner().into_iter())
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    PermissionsConfig::assigned(&assignments).map_err(|error| {
        let index = row.as_ref().column_index(column).unwrap_or_default();
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })
}

#[cfg(test)]
mod tests;
