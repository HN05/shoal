use std::collections::BTreeMap;

use shoal_protocol::config::permissions::{PermissionKey, PermissionsConfig};

crate::stored_record! {
    pub NarrowingRecord(BTreeMap<String, String>) in spaces.narrowing;
    samples = tests::narrowings();
}

pub fn narrowing_keys(narrowing: &PermissionsConfig) -> BTreeMap<String, String> {
    (PermissionKey::ALL.iter())
        .filter_map(|&key| Some((key.to_string(), narrowing.get(key)?.to_owned())))
        .collect()
}

pub fn assigned(keys: BTreeMap<String, String>) -> anyhow::Result<PermissionsConfig> {
    let assignments: Vec<String> = (keys.into_iter())
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    PermissionsConfig::assigned(&assignments)
}

#[cfg(test)]
mod tests;
