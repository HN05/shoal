//! The schemas the store keeps beside core, each a subsystem's.
use shoal_store::Schemas;

/// Each subsystem's schema, in the order they migrate after core.
pub(crate) const SCHEMAS: Schemas = &[
    &shoal_daemon_base::SCHEMA,
    &shoal_hub::SCHEMA,
    &shoal_spaces::SCHEMA,
    &shoal_agents::SCHEMA,
    &shoal_coordination::SCHEMA,
    &shoal_links::SCHEMA,
    &shoal_runner::SCHEMA,
    &shoal_repositories::SCHEMA,
    &shoal_leases::SCHEMA,
    &shoal_apps::SCHEMA,
    &shoal_devices::SCHEMA,
    &shoal_reviews::SCHEMA,
    &shoal_gate::SCHEMA,
    &shoal_demos::SCHEMA,
    &shoal_usage::SCHEMA,
    &shoal_watches::SCHEMA,
];

#[cfg(test)]
mod tests;
