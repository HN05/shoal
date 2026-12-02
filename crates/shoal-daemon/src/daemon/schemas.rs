//! The schemas the store keeps beside core, each a subsystem's.
use shoal_store::Schemas;

/// Each subsystem's schema, in the order they migrate after core.
pub(crate) const SCHEMAS: Schemas = &[
    &shoal_hub::SCHEMA,
    &shoal_spaces::SCHEMA,
    &shoal_agents::SCHEMA,
];

#[cfg(test)]
mod tests;
