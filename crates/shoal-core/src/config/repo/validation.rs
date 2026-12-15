use std::collections::BTreeMap;

use anyhow::Result;

use super::RepoConfig;
use crate::config_error::{at, ensure_combination};

pub(super) fn resources(config: &RepoConfig) -> Result<()> {
    for (name, resource) in &config.resources {
        let resources = BTreeMap::from([(name.clone(), resource.clone())]);
        at(
            &["resources", name],
            crate::resources::definitions(&resources, &BTreeMap::new()),
        )?;
    }
    for (name, pool) in &config.resource_pools {
        let pools = BTreeMap::from([(name.clone(), pool.clone())]);
        at(
            &["resource_pools", name],
            crate::resources::definitions(&BTreeMap::new(), &pools),
        )?;
    }
    for name in config.resources.keys() {
        ensure_combination(
            &[&["resource_pools", name], &["resources", name]],
            !config.resource_pools.contains_key(name),
            format_args!("resource and pool share the name {name}"),
        )?;
    }
    Ok(())
}
