//! The hub's schema: the tables the hub owns, with the migrations that bring
//! an older database to this build's version. They live apart from the rest
//! of the hub so that two changes that each add a migration conflict here.
use shoal_store::schema::{FieldEdit, Floor, Migration, Schema, Step};

mod known_tree;
mod operations;

/// The hub's schema, whose version 1 holds what core's migrations made of
/// its tables.
pub static SCHEMA: Schema = Schema {
    name: "hub",
    package: "crates/shoal-hub",
    version: 28,
    floor: Floor::InCore,
    migrations: MIGRATIONS,
    rebuilds: REBUILDS,
    generated: include_str!("migrations/schema.sql"),
    handed_over: &[],
};

/// The schemas beside core that the stores of the hub's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`, from version 2.
const MIGRATIONS: &[Migration] = &[
    (
        2,
        include_str!("migrations/0002_ci_job_rerun_records.sql"),
        None,
    ),
    (3, include_str!("migrations/0003_expiry_indexes.sql"), None),
    (
        4,
        include_str!("migrations/0004_drop_unread_times.sql"),
        None,
    ),
    (
        5,
        include_str!("migrations/0005_overlap_attempt_records.sql"),
        None,
    ),
    (6, include_str!("migrations/0006_key_records.sql"), None),
    (
        7,
        include_str!("migrations/0007_kept_number_records.sql"),
        None,
    ),
    (8, include_str!("migrations/0008_member_records.sql"), None),
    (
        9,
        include_str!("migrations/0009_dark_lag_records.sql"),
        None,
    ),
    (
        10,
        include_str!("migrations/0010_value_fetch_records.sql"),
        None,
    ),
    (
        11,
        include_str!("migrations/0011_shared_item_revisions.sql"),
        None,
    ),
    (
        12,
        include_str!("migrations/0012_alert_copy_records.sql"),
        None,
    ),
    (13, include_str!("migrations/0013_pool_records.sql"), None),
    (
        14,
        include_str!("migrations/0014_package_state_records.sql"),
        None,
    ),
    (
        15,
        include_str!("migrations/0015_package_records.sql"),
        None,
    ),
    (
        16,
        include_str!("migrations/0016_held_call_records.sql"),
        None,
    ),
    (
        17,
        include_str!("migrations/0017_directory_records.sql"),
        None,
    ),
    (
        18,
        include_str!("migrations/0018_unlisted_packages_owner.sql"),
        None,
    ),
    (
        19,
        include_str!("migrations/0019_package_send_operations.sql"),
        Some(Step::Before(operations::create_member)),
    ),
    (
        20,
        include_str!("migrations/0020_kept_package_operations.sql"),
        Some(Step::Before(operations::create_directory)),
    ),
    (
        21,
        include_str!("migrations/0021_ticket_operations.sql"),
        Some(Step::Before(operations::create_machine)),
    ),
    (
        22,
        include_str!("migrations/0022_handover_operations.sql"),
        None,
    ),
    (
        23,
        include_str!("migrations/0023_known_tree_worktrees.sql"),
        Some(Step::Before(known_tree::nest_worktrees)),
    ),
    (
        24,
        include_str!("migrations/0024_pool_single_record.sql"),
        None,
    ),
    (
        25,
        include_str!("migrations/0025_space_reads.sql"),
        Some(Step::Fields(&[
            FieldEdit::drop("hub_machine_operations", "record", &["within"]),
            FieldEdit::drop("hub_machine_operations", "record", &["destination"]),
            FieldEdit::drop("hub_directory_operations", "record", &["within"]),
        ])),
    ),
    (
        26,
        include_str!("migrations/0026_overlap_found_at.sql"),
        None,
    ),
    (
        27,
        include_str!("migrations/0027_space_claim_records.sql"),
        None,
    ),
    (
        28,
        include_str!("migrations/0028_repository_numbers.sql"),
        None,
    ),
];

/// The migrations that rebuild a table others reference.
const REBUILDS: &[i64] = &[8];

#[cfg(test)]
mod tests;
