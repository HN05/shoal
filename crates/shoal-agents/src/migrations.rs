//! The agents schema: the tables of `shoal-agents` that only it and the
//! daemon use, with the migrations that bring an older database to this
//! build's version. They live apart from the rest of the subsystem so
//! that two changes that each add a migration conflict here.
use shoal_store::schema::{FieldEdit, Floor, Migration, Schema, Step};

mod operations;
mod typed_end_causes;

/// The agents schema, whose version 1 holds what core's migrations made of
/// its tables.
pub static SCHEMA: Schema = Schema {
    name: "agents",
    package: "crates/shoal-agents",
    version: 13,
    floor: Floor::InCore,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    handed_over: &[],
    kinds: &[],
    table_references: &[],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`, from version 2.
const MIGRATIONS: &[Migration] = &[
    (2, include_str!("migrations/0002_saved_agents.sql"), None),
    (
        3,
        include_str!("migrations/0003_execution_records.sql"),
        None,
    ),
    (4, include_str!("migrations/0004_machine_records.sql"), None),
    (5, include_str!("migrations/0005_place_records.sql"), None),
    (
        6,
        include_str!("migrations/0006_engagement_records.sql"),
        None,
    ),
    (7, include_str!("migrations/0007_turn_records.sql"), None),
    (
        8,
        include_str!("migrations/0008_restart_operations.sql"),
        Some(Step::Before(operations::create)),
    ),
    (
        9,
        include_str!("migrations/0009_typed_end_causes.sql"),
        Some(Step::Before(typed_end_causes::type_causes)),
    ),
    (10, include_str!("migrations/0010_saved_work.sql"), None),
    (
        11,
        include_str!("migrations/0011_control_any_space.sql"),
        Some(Step::Fields(CONTROL_ANY_SPACE_FIELDS)),
    ),
    (
        12,
        include_str!("migrations/0012_execution_stop_requests.sql"),
        None,
    ),
    (
        13,
        include_str!("migrations/0013_no_placement_blockers.sql"),
        None,
    ),
];

/// The narrowings and the restarts' permission changes of the agents
/// schema's records, whose `any_space` permission is `control_any_space`.
const CONTROL_ANY_SPACE_FIELDS: &[FieldEdit] = &[
    FieldEdit::rename(
        "failed_launches",
        "narrowing",
        &["any_space"],
        "control_any_space",
    ),
    FieldEdit::rename(
        "queue_entries",
        "record",
        &["narrowing", "any_space"],
        "control_any_space",
    ),
    FieldEdit::rename(
        "saved_work",
        "record",
        &["narrowing", "any_space"],
        "control_any_space",
    ),
    FieldEdit::rename(
        "agent_operations",
        "record",
        &["restart", "change", "set", "any_space"],
        "control_any_space",
    ),
    FieldEdit::value(
        "agent_operations",
        "record",
        &["restart", "change", "dropped"],
        "any_space",
        "control_any_space",
    ),
];

#[cfg(test)]
mod tests;
