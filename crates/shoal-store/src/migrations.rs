//! Schema migrations: the version this build writes and the steps that
//! bring an older database to it. They live apart from the rest of the
//! store so that two changes that each add a migration conflict here.
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;

mod agent_modes;
mod alert_attachments;
mod alert_marks;
mod alert_places;
mod approval_columns;
mod approval_record_fields;
mod checkpoint_columns;
mod clean_request_columns;
mod completion_error;
mod conversion_chat_rows;
mod conversion_columns;
mod github_activity;
mod hub_numbers;
mod item_activity_states;
mod job_handles;
mod journal_shapes;
mod json_rows;
mod known_machines;
mod move_destination_kind;
mod moving_spaces;
mod pending_plan_columns;
mod place_origins;
mod post_alerts;
mod post_files;
mod post_surfaces;
mod queued_plans;
mod removed_space_columns;
mod request_branches;
mod review_targets;
mod run_usage_families;
mod simulator_columns;
mod space_blockers;
mod thread_outcomes;

/// The schema version this build writes.
pub const SCHEMA_VERSION: i64 = 389;

/// The schema version [`FLOOR_RELEASE`] wrote, the oldest a migration
/// starts from. Raising it also replaces the fixture the tests start from.
const FLOOR: i64 = 295;

/// The release that wrote [`FLOOR`], which brings an older database to it.
const FLOOR_RELEASE: &str = "v0.21.0";

/// Rust that checks or changes rows where SQL cannot; failure aborts the
/// upgrade.
type Rewrite = fn(&Connection) -> Result<()>;

/// When a migration's [`Rewrite`] runs.
pub(super) enum Step {
    /// Before its SQL, on the rows the SQL then reads or drops.
    Before(Rewrite),
    /// After its SQL, to fill the columns and tables it added.
    After(Rewrite),
}

/// A migration: the version it writes, its SQL and the Rust it runs.
type Migration = (i64, &'static str, Option<Step>);

// Append schema changes in version order, each in `migrations/<version>_<name>.sql`;
// startup recovery belongs in quarantine.
pub(super) const MIGRATIONS: &[Migration] = &[
    (
        296,
        include_str!("migrations/0296_review_held_reopens.sql"),
        None,
    ),
    (
        297,
        include_str!("migrations/0297_review_submits.sql"),
        None,
    ),
    (
        298,
        include_str!("migrations/0298_agent_handoffs.sql"),
        None,
    ),
    (299, include_str!("migrations/0299_run_usage.sql"), None),
    (300, include_str!("migrations/0300_post_surfaces.sql"), None),
    (
        301,
        include_str!("migrations/0301_drop_post_choices.sql"),
        Some(Step::Before(post_surfaces::rewrite_choices)),
    ),
    (
        302,
        include_str!("migrations/0302_github_activity_ids.sql"),
        Some(Step::Before(github_activity::key_by_database_ids)),
    ),
    (
        303,
        include_str!("migrations/0303_journal_event_shapes.sql"),
        Some(Step::Before(journal_shapes::rewrite_records)),
    ),
    (
        304,
        include_str!("migrations/0304_journal_append.sql"),
        None,
    ),
    (
        305,
        include_str!("migrations/0305_journal_columns.sql"),
        None,
    ),
    (
        306,
        include_str!("migrations/0306_seed_build_runs.sql"),
        None,
    ),
    (
        307,
        include_str!("migrations/0307_applied_reports.sql"),
        None,
    ),
    (
        308,
        include_str!("migrations/0308_placement_lifetime.sql"),
        None,
    ),
    (
        309,
        include_str!("migrations/0309_review_target_urls.sql"),
        None,
    ),
    (
        310,
        include_str!("migrations/0310_review_target_columns.sql"),
        Some(Step::Before(review_targets::move_urls)),
    ),
    (
        311,
        include_str!("migrations/0311_item_activity_states.sql"),
        None,
    ),
    (
        312,
        include_str!("migrations/0312_item_activity_state_columns.sql"),
        Some(Step::Before(item_activity_states::move_states)),
    ),
    (
        313,
        include_str!("migrations/0313_conversion_columns.sql"),
        None,
    ),
    (
        314,
        include_str!("migrations/0314_conversion_records.sql"),
        Some(Step::Before(conversion_columns::move_into_columns)),
    ),
    (
        315,
        include_str!("migrations/0315_alert_attachments.sql"),
        None,
    ),
    (
        316,
        include_str!("migrations/0316_drop_alert_attachments_column.sql"),
        Some(Step::Before(alert_attachments::move_paths)),
    ),
    (
        317,
        include_str!("migrations/0317_hub_number_columns.sql"),
        None,
    ),
    (
        318,
        include_str!("migrations/0318_drop_hub_number_json.sql"),
        Some(Step::Before(hub_numbers::move_numbers)),
    ),
    (
        319,
        include_str!("migrations/0319_approval_columns.sql"),
        None,
    ),
    (
        320,
        include_str!("migrations/0320_approval_records.sql"),
        Some(Step::Before(approval_columns::move_queried_fields)),
    ),
    (
        321,
        include_str!("migrations/0321_thread_outcome_columns.sql"),
        None,
    ),
    (
        322,
        include_str!("migrations/0322_thread_outcome_kinds.sql"),
        Some(Step::Before(thread_outcomes::split_outcomes)),
    ),
    (
        323,
        include_str!("migrations/0323_thread_post_files.sql"),
        None,
    ),
    (
        324,
        include_str!("migrations/0324_drop_post_file_lists.sql"),
        Some(Step::Before(post_files::list_post_files)),
    ),
    (
        325,
        include_str!("migrations/0325_agent_events_by_time.sql"),
        Some(Step::Before(agent_modes::record_modes)),
    ),
    (
        326,
        include_str!("migrations/0326_simulator_columns.sql"),
        Some(Step::Before(simulator_columns::move_fields)),
    ),
    (
        327,
        include_str!("migrations/0327_clean_request_columns.sql"),
        Some(Step::Before(clean_request_columns::move_fields)),
    ),
    (
        328,
        include_str!("migrations/0328_agent_oom_kills.sql"),
        None,
    ),
    (
        329,
        include_str!("migrations/0329_checkpoint_columns.sql"),
        Some(Step::Before(checkpoint_columns::drop_column_fields)),
    ),
    (
        330,
        include_str!("migrations/0330_pending_plan_columns.sql"),
        Some(Step::After(pending_plan_columns::move_source_fields)),
    ),
    (
        331,
        include_str!("migrations/0331_removed_space_columns.sql"),
        Some(Step::After(removed_space_columns::move_fields)),
    ),
    (
        332,
        include_str!("migrations/0332_completion_error.sql"),
        Some(Step::After(completion_error::move_error)),
    ),
    (
        333,
        include_str!("migrations/0333_completion_error_trigger.sql"),
        None,
    ),
    (
        334,
        include_str!("migrations/0334_space_blockers.sql"),
        Some(Step::After(space_blockers::move_blockers)),
    ),
    (
        335,
        include_str!("migrations/0335_move_destination_kind.sql"),
        Some(Step::After(move_destination_kind::move_kind)),
    ),
    (
        336,
        include_str!("migrations/0336_move_destination_kind_required.sql"),
        None,
    ),
    (
        337,
        include_str!("migrations/0337_queued_plans.sql"),
        Some(Step::Before(queued_plans::drop_column_copies)),
    ),
    (338, include_str!("migrations/0338_place_columns.sql"), None),
    (
        339,
        include_str!("migrations/0339_place_origins.sql"),
        Some(Step::Before(place_origins::move_into_columns)),
    ),
    (
        340,
        include_str!("migrations/0340_job_handle_columns.sql"),
        None,
    ),
    (
        341,
        include_str!("migrations/0341_job_handles.sql"),
        Some(Step::Before(job_handles::move_into_columns)),
    ),
    (
        342,
        include_str!("migrations/0342_approval_record_fields.sql"),
        Some(Step::Before(approval_record_fields::drop_unwritten_fields)),
    ),
    (
        343,
        include_str!("migrations/0343_run_usage_families.sql"),
        Some(Step::After(run_usage_families::fill_families)),
    ),
    (344, include_str!("migrations/0344_json_columns.sql"), None),
    (
        345,
        include_str!("migrations/0345_hub_member_numbers.sql"),
        None,
    ),
    (
        346,
        include_str!("migrations/0346_alert_places.sql"),
        Some(Step::Before(alert_places::place_copies)),
    ),
    (
        347,
        include_str!("migrations/0347_alert_number_reuse.sql"),
        None,
    ),
    (
        348,
        include_str!("migrations/0348_alert_copy_places.sql"),
        Some(Step::Before(alert_marks::place_held_marks)),
    ),
    (
        349,
        include_str!("migrations/0349_known_machine_numbers.sql"),
        Some(Step::Before(known_machines::number_machines)),
    ),
    (
        350,
        include_str!("migrations/0350_post_alert_places.sql"),
        Some(Step::Before(post_alerts::place_summary_posts)),
    ),
    (
        351,
        include_str!("migrations/0351_machine_caffeine.sql"),
        None,
    ),
    (
        352,
        include_str!("migrations/0352_one_space_record.sql"),
        None,
    ),
    (353, include_str!("migrations/0353_queue_space.sql"), None),
    (
        354,
        include_str!("migrations/0354_demo_launch_names.sql"),
        None,
    ),
    (
        355,
        include_str!("migrations/0355_gate_session_rules.sql"),
        None,
    ),
    (
        356,
        include_str!("migrations/0356_kept_link_messages.sql"),
        None,
    ),
    (
        357,
        include_str!("migrations/0357_hub_dark_machines.sql"),
        None,
    ),
    (
        358,
        include_str!("migrations/0358_hub_takeover_wait.sql"),
        None,
    ),
    (359, include_str!("migrations/0359_hub_dark_busy.sql"), None),
    (
        360,
        include_str!("migrations/0360_hub_package_hand_overs.sql"),
        None,
    ),
    (
        361,
        include_str!("migrations/0361_hub_issue_overlaps.sql"),
        None,
    ),
    (
        362,
        include_str!("migrations/0362_conversion_chat_rows.sql"),
        Some(Step::Before(conversion_chat_rows::type_chat_rows)),
    ),
    (
        363,
        include_str!("migrations/0363_place_watchers.sql"),
        None,
    ),
    (
        364,
        include_str!("migrations/0364_conflicts_between_spaces.sql"),
        None,
    ),
    (
        365,
        include_str!("migrations/0365_trigger_issues.sql"),
        None,
    ),
    (
        366,
        include_str!("migrations/0366_hub_reserved_renumberings.sql"),
        None,
    ),
    (
        367,
        include_str!("migrations/0367_moving_spaces.sql"),
        Some(Step::After(moving_spaces::fill)),
    ),
    (
        368,
        include_str!("migrations/0368_workspace_builds_on.sql"),
        None,
    ),
    (
        369,
        include_str!("migrations/0369_kept_records_owners.sql"),
        None,
    ),
    (
        370,
        include_str!("migrations/0370_repository_triggers_owner.sql"),
        None,
    ),
    (371, include_str!("migrations/0371_space_orphans.sql"), None),
    (
        372,
        include_str!("migrations/0372_space_cascades.sql"),
        None,
    ),
    (373, include_str!("migrations/0373_claims.sql"), None),
    (
        374,
        include_str!("migrations/0374_space_disposable.sql"),
        None,
    ),
    (
        375,
        include_str!("migrations/0375_hub_dark_tried.sql"),
        None,
    ),
    (
        376,
        include_str!("migrations/0376_review_answered_posts.sql"),
        None,
    ),
    (377, include_str!("migrations/0377_ci_job_taken.sql"), None),
    (
        378,
        include_str!("migrations/0378_membership_name_link.sql"),
        None,
    ),
    (379, include_str!("migrations/0379_hub_pool.sql"), None),
    (
        380,
        include_str!("migrations/0380_placement_blockers.sql"),
        None,
    ),
    (
        381,
        include_str!("migrations/0381_branch_change_kinds.sql"),
        Some(Step::After(request_branches::fill)),
    ),
    (382, include_str!("migrations/0382_root_space.sql"), None),
    (
        383,
        include_str!("migrations/0383_alert_recipients.sql"),
        None,
    ),
    (
        384,
        include_str!("migrations/0384_thread_parties.sql"),
        None,
    ),
    (
        385,
        include_str!("migrations/0385_approval_deciders.sql"),
        None,
    ),
    (
        386,
        include_str!("migrations/0386_review_openers.sql"),
        None,
    ),
    (
        387,
        include_str!("migrations/0387_lease_acquirers.sql"),
        None,
    ),
    (
        388,
        include_str!("migrations/0388_restart_askers.sql"),
        None,
    ),
    (389, include_str!("migrations/0389_file_parents.sql"), None),
];

/// The migrations that rebuild a table others reference, which run on their
/// own with foreign keys off, so dropping the old table deletes nothing that
/// references it.
const REBUILDS: &[i64] = &[341, 344, 352, 353, 372, 383, 384, 386, 387];

/// The schema the migrations up to [`SCHEMA_VERSION`] make. A new database
/// takes it in one step: SQLite checks the whole schema on every
/// `ALTER TABLE`, so applying each migration in turn takes a good part of a
/// second on a busy machine. The tests check that it matches the
/// migrations, and say how to write it anew.
const SCHEMA: &str = include_str!("migrations/schema.sql");

pub(super) fn migrate(db: &mut Connection) -> Result<()> {
    // A migration's writes can fire the triggers that record events.
    crate::journal::register(db)?;
    if is_new(db)? {
        return create_current(db);
    }
    migrate_until(db, SCHEMA_VERSION)
}

/// Apply the migrations of `db` up to the version `target`. Tests stop at
/// a version to give it rows in that version's shape.
fn migrate_until(db: &mut Connection, target: i64) -> Result<()> {
    let version = migratable_version(db)?;
    for batch in batches_between(version, target) {
        apply_batch(db, &batch)?;
    }
    Ok(())
}

/// Whether `db` holds nothing yet.
fn is_new(db: &Connection) -> Result<bool> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let objects: i64 = db.query_row("SELECT COUNT(*) FROM sqlite_schema", [], |row| row.get(0))?;
    Ok(version == 0 && objects == 0)
}

/// Give the new database `db` the current [`SCHEMA`].
fn create_current(db: &mut Connection) -> Result<()> {
    let tx = db.transaction()?;
    tx.execute_batch(SCHEMA)
        .context("create the current schema")?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(())
}

/// The schema version of `db`, refused unless the migrations take it from
/// there: one below [`FLOOR`] is left to [`FLOOR_RELEASE`], and a newer
/// version's to that version.
fn migratable_version(db: &Connection) -> Result<i64> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    ensure!(
        version >= FLOOR,
        "the state database was written by a Shoal version older than {FLOOR_RELEASE}, \
         whose schema this version migrates from; start Shoal {FLOOR_RELEASE} once \
         before this version"
    );
    ensure!(
        version <= SCHEMA_VERSION,
        "state database was written by a newer Shoal version"
    );
    Ok(version)
}

/// The migrations after `version` up to `until`, in batches that each share
/// a transaction; a rebuild runs on its own.
fn batches_between(version: i64, until: i64) -> Vec<Vec<&'static Migration>> {
    let pending = (MIGRATIONS.iter()).filter(|(target, ..)| (version + 1..=until).contains(target));
    let mut batches: Vec<Vec<&Migration>> = Vec::new();
    for migration in pending {
        match batches.last_mut() {
            Some(batch)
                if !REBUILDS.contains(&migration.0)
                    && !batch.iter().any(|(target, ..)| REBUILDS.contains(target)) =>
            {
                batch.push(migration)
            }
            _ => batches.push(vec![migration]),
        }
    }
    batches
}

/// Apply `batch`, with foreign keys off while it rebuilds a table.
fn apply_batch(db: &mut Connection, batch: &[&Migration]) -> Result<()> {
    let rebuilds = batch.iter().any(|(target, ..)| REBUILDS.contains(target));
    if rebuilds {
        db.pragma_update(None, "foreign_keys", false)?;
    }
    let applied = apply(db, batch, rebuilds);
    if rebuilds {
        db.pragma_update(None, "foreign_keys", true)?;
    }
    applied
}

/// Apply `batch` in one transaction, which a rebuild leaves only when every
/// foreign key still holds.
fn apply(db: &mut Connection, batch: &[&Migration], rebuilds: bool) -> Result<()> {
    let tx = db.transaction()?;
    for (target, sql, step) in batch {
        if let Some(Step::Before(rewrite)) = step {
            rewrite(&tx).with_context(|| format!("prepare schema migration {target}"))?;
        }
        tx.execute_batch(sql)
            .with_context(|| format!("apply schema migration {target}"))?;
        if let Some(Step::After(rewrite)) = step {
            rewrite(&tx).with_context(|| format!("fill schema migration {target}"))?;
        }
        tx.pragma_update(None, "user_version", target)?;
    }
    if rebuilds {
        let violations: i64 =
            tx.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })?;
        ensure!(
            violations == 0,
            "a rebuilt table broke {violations} references"
        );
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests;
