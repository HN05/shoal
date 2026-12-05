//! The core schema: the store's own tables and those another schema's
//! tables reference, with the migrations that bring an older database to
//! this build's version. They live apart from the rest of the store so that
//! two changes that each add a migration conflict here.
use crate::schema::{EACH, FieldEdit, Floor, HandedOver, Migration, Schema, Step};

mod agent_modes;
mod alert_attachments;
mod alert_marks;
mod alert_places;
mod approval_columns;
mod approval_record_fields;
mod blocker_refusals;
mod checkpoint_columns;
mod clean_request_columns;
mod completion_error;
mod conversion_chat_rows;
mod conversion_columns;
mod github_activity;
mod hub_numbers;
mod item_activity_states;
mod job_handles;
mod journal_in_log;
mod journal_shapes;
mod json_rows;
mod known_machines;
mod move_destination_kind;
mod moving_spaces;
mod nested_worktrees;
mod pending_plan_columns;
mod place_origins;
mod post_alerts;
mod post_files;
mod post_surfaces;
mod queued_plans;
mod removal_directories;
mod removal_parents;
mod removed_space_columns;
mod repository_operations;
mod request_branches;
mod review_targets;
mod run_usage_families;
mod simulator_columns;
mod space_blockers;
mod space_operations;
mod thread_outcomes;
mod typed_end_causes;

/// The core schema.
pub static CORE: Schema = Schema {
    name: "core",
    package: "crates/shoal-store",
    version: SCHEMA_VERSION,
    floor: Floor::At(295),
    migrations: MIGRATIONS,
    rebuilds: REBUILDS,
    generated: include_str!("migrations/schema.sql"),
    handed_over: HANDED_OVER,
};

/// The version of the core schema this build writes.
pub const SCHEMA_VERSION: i64 = 446;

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
    (390, include_str!("migrations/0390_demo_starts.sql"), None),
    (
        391,
        include_str!("migrations/0391_space_operations.sql"),
        Some(Step::Before(space_operations::create)),
    ),
    (
        392,
        include_str!("migrations/0392_drop_conversion_prepared.sql"),
        Some(Step::Fields(&[FieldEdit::drop(
            "space_operations",
            "record",
            &["prepared"],
        )])),
    ),
    (
        393,
        include_str!("migrations/0393_review_mark_records.sql"),
        None,
    ),
    (
        394,
        include_str!("migrations/0394_branch_intent_records.sql"),
        None,
    ),
    (
        395,
        include_str!("migrations/0395_removal_record_values.sql"),
        None,
    ),
    (
        396,
        include_str!("migrations/0396_completion_records.sql"),
        None,
    ),
    (
        397,
        include_str!("migrations/0397_space_file_records.sql"),
        None,
    ),
    (398, include_str!("migrations/0398_change_log.sql"), None),
    (
        399,
        include_str!("migrations/0399_turn_retry_records.sql"),
        None,
    ),
    (
        400,
        include_str!("migrations/0400_agent_state_records.sql"),
        None,
    ),
    (
        401,
        include_str!("migrations/0401_execution_records.sql"),
        None,
    ),
    (
        402,
        include_str!("migrations/0402_owned_place_records.sql"),
        None,
    ),
    (403, include_str!("migrations/0403_queue_records.sql"), None),
    (
        404,
        include_str!("migrations/0404_approval_gate_records.sql"),
        None,
    ),
    (
        405,
        include_str!("migrations/0405_thread_journal.sql"),
        None,
    ),
    (406, include_str!("migrations/0406_thread_states.sql"), None),
    (
        407,
        include_str!("migrations/0407_space_link_details.sql"),
        None,
    ),
    (408, include_str!("migrations/0408_ci_job_claims.sql"), None),
    (
        409,
        include_str!("migrations/0409_turn_retry_narrowing.sql"),
        None,
    ),
    (
        410,
        include_str!("migrations/0410_agent_state_narrowing.sql"),
        None,
    ),
    (
        411,
        include_str!("migrations/0411_pending_source_records.sql"),
        None,
    ),
    (
        412,
        include_str!("migrations/0412_workspace_records.sql"),
        None,
    ),
    (413, include_str!("migrations/0413_space_records.sql"), None),
    (
        414,
        include_str!("migrations/0414_workspace_lifecycle_records.sql"),
        None,
    ),
    (415, include_str!("migrations/0415_space_tasks.sql"), None),
    (
        416,
        include_str!("migrations/0416_queue_narrowing.sql"),
        None,
    ),
    (
        417,
        include_str!("migrations/0417_blocker_refusals.sql"),
        Some(Step::Before(blocker_refusals::drop_refusals)),
    ),
    (418, include_str!("migrations/0418_claim_states.sql"), None),
    (419, include_str!("migrations/0419_lease_records.sql"), None),
    (
        420,
        include_str!("migrations/0420_repository_records.sql"),
        None,
    ),
    (
        421,
        include_str!("migrations/0421_demo_narrowing.sql"),
        None,
    ),
    (
        422,
        include_str!("migrations/0422_demo_launch_fields.sql"),
        Some(Step::Fields(DEMO_LAUNCH_FIELDS)),
    ),
    (
        423,
        include_str!("migrations/0423_space_numbers_owner.sql"),
        None,
    ),
    (
        424,
        include_str!("migrations/0424_base_removal_owner.sql"),
        None,
    ),
    (
        425,
        include_str!("migrations/0425_bulk_retention_owner.sql"),
        None,
    ),
    (
        426,
        include_str!("migrations/0426_turn_retry_ends_owner.sql"),
        None,
    ),
    (
        427,
        include_str!("migrations/0427_hidden_root_space.sql"),
        None,
    ),
    (
        428,
        include_str!("migrations/0428_repository_move_operations.sql"),
        Some(Step::Before(repository_operations::create)),
    ),
    (
        429,
        include_str!("migrations/0429_repository_removal_operations.sql"),
        None,
    ),
    (
        430,
        include_str!("migrations/0430_removal_directory_records.sql"),
        Some(Step::Before(removal_directories::carry)),
    ),
    (
        431,
        include_str!("migrations/0431_typed_end_causes.sql"),
        Some(Step::Before(typed_end_causes::type_causes)),
    ),
    (
        432,
        include_str!("migrations/0432_move_operations.sql"),
        None,
    ),
    (
        433,
        include_str!("migrations/0433_control_any_space.sql"),
        Some(Step::Fields(CONTROL_ANY_SPACE_FIELDS)),
    ),
    (
        434,
        include_str!("migrations/0434_attached_space_kind.sql"),
        Some(Step::Fields(&[FieldEdit::drop(
            "space_events",
            "record",
            &["file", "space", "kind"],
        )])),
    ),
    (
        435,
        include_str!("migrations/0435_nested_worktrees.sql"),
        Some(Step::Before(nested_worktrees::nest)),
    ),
    (436, include_str!("migrations/0436_system_space.sql"), None),
    (437, include_str!("migrations/0437_log_by_class.sql"), None),
    (438, include_str!("migrations/0438_log_blocks.sql"), None),
    (
        439,
        include_str!("migrations/0439_no_placement_blocker_events.sql"),
        None,
    ),
    (
        440,
        include_str!("migrations/0440_parent_records.sql"),
        None,
    ),
    (
        441,
        include_str!("migrations/0441_log_entry_kinds.sql"),
        None,
    ),
    (
        442,
        include_str!("migrations/0442_removal_parents.sql"),
        Some(Step::Before(removal_parents::name_parents)),
    ),
    (
        443,
        include_str!("migrations/0443_journal_in_log.sql"),
        Some(Step::Before(journal_in_log::move_events)),
    ),
    (
        444,
        include_str!("migrations/0444_journal_bounds.sql"),
        None,
    ),
    (
        445,
        include_str!("migrations/0445_space_reads.sql"),
        Some(Step::Fields(SPACE_READS_FIELDS)),
    ),
    (
        446,
        include_str!("migrations/0446_repository_numbers.sql"),
        None,
    ),
];

/// The workspace a chat ran in, which the records of a removed chat and of
/// a converting one no longer keep, since a space only reads another's
/// worktree.
const SPACE_READS_FIELDS: &[FieldEdit] = &[
    FieldEdit::drop("removed_spaces", "record", &["chat", "workspace"]),
    FieldEdit::drop("space_operations", "record", &["chat", "within_id"]),
];

/// The fields of a demo's launch that core's record drops once
/// demo_launches keeps them: its own and those of the place it runs in.
const DEMO_LAUNCH_FIELDS: &[FieldEdit] = &[
    FieldEdit::drop("demos", "record", &["id"]),
    FieldEdit::drop("demos", "record", &["open"]),
    FieldEdit::drop("demos", "record", &["scheme"]),
    FieldEdit::drop("demos", "record", &["viewer_command"]),
    FieldEdit::drop("demos", "record", &["host"]),
    FieldEdit::drop("demos", "record", &["group"]),
    FieldEdit::drop("demos", "record", &["place"]),
    FieldEdit::drop("demos", "record", &["data"]),
    FieldEdit::drop("demos", "record", &["owned"]),
    FieldEdit::drop("demos", "record", &["instance"]),
    FieldEdit::drop("demos", "record", &["nested"]),
];

/// The narrowings of core's records, whose `any_space` permission is
/// `control_any_space`.
const CONTROL_ANY_SPACE_FIELDS: &[FieldEdit] = &[
    FieldEdit::rename("spaces", "narrowing", &["any_space"], "control_any_space"),
    FieldEdit::rename(
        "executions",
        "record",
        &["narrowing", "any_space"],
        "control_any_space",
    ),
    FieldEdit::rename(
        "removed_spaces",
        "record",
        &["chat", "narrowing", "any_space"],
        "control_any_space",
    ),
    FieldEdit::rename(
        "removed_spaces",
        "record",
        &["agents", EACH, "record", "narrowing", "any_space"],
        "control_any_space",
    ),
    FieldEdit::rename(
        "removed_spaces",
        "record",
        &["last_sessions", EACH, "narrowing", "any_space"],
        "control_any_space",
    ),
    FieldEdit::rename(
        "space_operations",
        "record",
        &["carrying", "taking", "narrowing", "any_space"],
        "control_any_space",
    ),
    FieldEdit::rename(
        "space_operations",
        "record",
        &["chat", "narrowing", "any_space"],
        "control_any_space",
    ),
    FieldEdit::rename(
        "space_operations",
        "record",
        &["taking", "narrowing", "any_space"],
        "control_any_space",
    ),
];

/// The migrations that rebuild a table others reference.
const REBUILDS: &[i64] = &[
    341, 344, 352, 353, 372, 383, 384, 386, 387, 401, 403, 406, 409, 410, 413, 416, 418, 419, 420,
    445, 446,
];

/// The tables and views of other schemas that core's migrations make.
const HANDED_OVER: &[HandedOver] = &[
    // Made by core's migrations up to 380.
    HandedOver {
        to: "hub",
        tables: &[
            "hub_alert_numbers",
            "hub_ci_job_reruns",
            "hub_dark_busy",
            "hub_dark_lags",
            "hub_dark_tried",
            "hub_escalated_threads",
            "hub_forward_nonces",
            "hub_freed_alert_numbers",
            "hub_held_numbers",
            "hub_identity",
            "hub_issue_overlap_deliveries",
            "hub_issue_overlaps",
            "hub_kept_numbers",
            "hub_kept_removed",
            "hub_known_tree",
            "hub_members",
            "hub_membership",
            "hub_move_fences",
            "hub_numbering",
            "hub_numbering_spares",
            "hub_numbers",
            "hub_outbox",
            "hub_package_states",
            "hub_packages",
            "hub_pool",
            "hub_pool_steps",
            "hub_presence",
            "hub_queue",
            "hub_repositories",
            "hub_reserved_numbers",
            "hub_shared_items",
            "hub_space_claims",
            "hub_space_copies",
            "hub_spaces",
            "hub_takeovers",
            "hub_user_alerts",
            "hub_value_fetches",
            "shared_items",
        ],
    },
    // Made by core's migrations up to 372.
    HandedOver {
        to: "spaces",
        tables: &[
            "changed_on_both_sides",
            "chat_marks",
            "checkpoint_numbers",
            "checkpoints",
            "cleanup_grace",
            "conflicts_between_spaces",
            "kept_branches",
            "merges",
            "moved_parents",
            "pending_moves",
            "removal_directories",
            "space_blockers",
            "space_holds",
            "space_priority",
            "space_progress",
            "waiting_preparations",
        ],
    },
    // Made by core's migrations up to 388, and space_turns,
    // execution_registrations, owned_places and failed_launches up to the
    // migrations that keep their values in records, and turn_retries,
    // agent_states and queue_entries up to those that narrow their core
    // tables.
    HandedOver {
        to: "agents",
        tables: &[
            "agent_oom_kills",
            "agent_queue_blockers",
            "agent_restarts",
            "agent_states",
            "agent_stops",
            "execution_registrations",
            "execution_subagent_requests",
            "execution_subagents",
            "execution_unretried_turns",
            "execution_upstream_resets",
            "failed_launches",
            "machine_caffeine",
            "machine_pause",
            "owned_places",
            "place_watcher_env",
            "place_watchers",
            "queue_entries",
            "reply_times",
            "repository_agent_environments",
            "session_cleanup",
            "space_engagement",
            "space_sleep",
            "space_turns",
            "space_wake_timers",
            "started_launches",
            "turn_retries",
        ],
    },
    // Made by core's migrations up to 390.
    HandedOver {
        to: "coordination",
        tables: &[
            "space_change_bases",
            "space_change_commands",
            "space_change_numbers",
            "space_changes",
            "space_edit_reports",
            "space_scopes",
            "thread_code",
            "thread_holders",
            "thread_links",
            "thread_post_changes",
            "thread_post_files",
        ],
    },
    // Made by core's migrations up to 390.
    HandedOver {
        to: "links",
        tables: &[
            "agent_assigned_issues",
            "issue_assignments",
            "merge_runs",
            "pending_updates",
            "pr_activity",
            "pr_cleanup",
            "space_item_activity",
            "space_pr_titles",
        ],
    },
    // Made by core's migrations up to 390.
    HandedOver {
        to: "runner",
        tables: &[
            "ci_job_reruns",
            "ci_passed_jobs",
            "runners",
            "trigger_issues",
            "trigger_keys",
            "trigger_runs",
            "trigger_states",
        ],
    },
    // Made by core's migrations up to 406.
    HandedOver {
        to: "coordination",
        tables: &["space_current_thread", "thread_posts", "thread_states"],
    },
    // Made by core's migrations up to 407.
    HandedOver {
        to: "links",
        tables: &["space_issue_details", "space_item_details"],
    },
    // Made by core's migrations up to 408.
    HandedOver {
        to: "runner",
        tables: &["ci_job_claims"],
    },
    // Made by core's migrations up to 408.
    HandedOver {
        to: "repositories",
        tables: &["contribution_grace"],
    },
    // Made by core's migrations up to 408.
    HandedOver {
        to: "leases",
        tables: &[
            "container_projects",
            "repository_resource_leases",
            "simulator_clean_requests",
        ],
    },
    // Made by core's migrations up to 408.
    HandedOver {
        to: "daemon-base",
        tables: &[
            "claim_subjects",
            "forge_hosts",
            "hub_alert_numbering",
            "hub_alert_numbering_spares",
            "hub_unconfirmed_alerts",
            "run_usage",
        ],
    },
    // Made by core's migrations up to 414.
    HandedOver {
        to: "apps",
        tables: &["app_entries", "app_revisions"],
    },
    // Made by core's migrations up to 414.
    HandedOver {
        to: "reviews",
        tables: &[
            "gate_sessions",
            "gate_verdicts",
            "review_answered_posts",
            "review_reopens",
            "reviews",
        ],
    },
    // Made by core's migrations up to 414, and demo_launches up to the
    // migration that narrows demos.
    HandedOver {
        to: "demos",
        tables: &["demo_launches", "demo_starts", "demo_viewers"],
    },
    // Made by core's migrations up to 417.
    HandedOver {
        to: "daemon-base",
        tables: &["alert_attachments", "alert_sequence", "alerts"],
    },
    // Made by core's migrations up to 418.
    HandedOver {
        to: "daemon-base",
        tables: &["claim_states"],
    },
];

#[cfg(test)]
mod tests;
