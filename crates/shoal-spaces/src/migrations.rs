//! The spaces schema: the tables of `shoal-spaces` that only it and the
//! daemon use, with the migrations that bring an older database to this
//! build's version. They live apart from the rest of the subsystem so
//! that two changes that each add a migration conflict here.
use shoal_store::schema::{FieldEdit, Floor, Migration, Schema, Step};

mod blocking_items;
mod removed_operations;

/// The spaces schema, whose version 1 holds what core's migrations made of
/// its tables.
pub static SCHEMA: Schema = Schema {
    name: "spaces",
    package: "crates/shoal-spaces",
    version: 20,
    floor: Floor::InCore,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    handed_over: &[],
    kinds: &[],
    table_references: &[],
};

/// The schemas beside core that the stores of the subsystem's tests keep:
/// coordination's too, since the subsystem runs coordination's service.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[
    &SCHEMA,
    &shoal_coordination::SCHEMA,
    &shoal_daemon_base::SCHEMA,
];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`, from version 2.
const MIGRATIONS: &[Migration] = &[
    (2, include_str!("migrations/0002_blocker_records.sql"), None),
    (
        3,
        include_str!("migrations/0003_blocker_dependency_changes.sql"),
        None,
    ),
    (4, include_str!("migrations/0004_hold_records.sql"), None),
    (
        5,
        include_str!("migrations/0005_conflict_check_records.sql"),
        None,
    ),
    (6, include_str!("migrations/0006_grace_records.sql"), None),
    (
        7,
        include_str!("migrations/0007_kept_branch_records.sql"),
        None,
    ),
    (
        8,
        include_str!("migrations/0008_checkpoint_numbering_records.sql"),
        None,
    ),
    (
        9,
        include_str!("migrations/0009_checkpoint_expiry.sql"),
        None,
    ),
    (10, include_str!("migrations/0010_merge_records.sql"), None),
    (
        11,
        include_str!("migrations/0011_conflict_target_records.sql"),
        None,
    ),
    (12, include_str!("migrations/0012_progress_times.sql"), None),
    (
        13,
        include_str!("migrations/0013_blocker_sections.sql"),
        None,
    ),
    (
        14,
        include_str!("migrations/0014_blocker_section_items.sql"),
        Some(Step::After(blocking_items::queue)),
    ),
    (
        15,
        include_str!("migrations/0015_drop_removal_directories.sql"),
        None,
    ),
    (
        16,
        include_str!("migrations/0016_removed_space_operations.sql"),
        Some(Step::Before(removed_operations::create)),
    ),
    (
        17,
        include_str!("migrations/0017_drop_pending_moves.sql"),
        None,
    ),
    (
        18,
        include_str!("migrations/0018_moved_parents_cascade.sql"),
        None,
    ),
    (
        19,
        include_str!("migrations/0019_control_any_space.sql"),
        Some(Step::Fields(CONTROL_ANY_SPACE_FIELDS)),
    ),
    (
        20,
        include_str!("migrations/0020_no_placement_blockers.sql"),
        Some(Step::Fields(&[
            FieldEdit::drop("waiting_preparations", "steps", &["agent", "pooled"]),
            FieldEdit::drop("waiting_preparations", "steps", &["waiting", "pooled"]),
        ])),
    ),
];

/// The narrowings of a waiting preparation's steps, whose `any_space`
/// permission is `control_any_space`.
const CONTROL_ANY_SPACE_FIELDS: &[FieldEdit] = &[
    FieldEdit::rename(
        "waiting_preparations",
        "steps",
        &["agent", "narrowing", "any_space"],
        "control_any_space",
    ),
    FieldEdit::rename(
        "waiting_preparations",
        "steps",
        &["waiting", "narrowing", "any_space"],
        "control_any_space",
    ),
];

#[cfg(test)]
mod tests;
