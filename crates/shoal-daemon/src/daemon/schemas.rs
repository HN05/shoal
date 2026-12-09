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
    &shoal_reviews::SCHEMA,
    // After reviews, whose migration 7 drops the tables the gate's makes.
    &shoal_gate::SCHEMA,
    &shoal_demos::SCHEMA,
];

#[cfg(test)]
mod tests;
