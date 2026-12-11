//! How a record keeps a `--permission` narrowing, as spaces, executions,
//! queued launches and failed launches do: each key it sets with its value.
use std::collections::BTreeMap;

use shoal_protocol::config::permissions::{PermissionKey, PermissionsConfig};

crate::stored_record! {
    /// A `--permission` narrowing, by key.
    pub NarrowingRecord(BTreeMap<String, String>) in spaces.narrowing;
    samples = tests::narrowings();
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

#[cfg(test)]
mod tests;
