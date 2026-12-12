//! The core schema: the store's own tables and those another schema's
//! tables reference, with the migrations that bring an older database to
//! this build's version. They live apart from the rest of the store so that
//! two changes that each add a migration conflict here.
use crate::agent_handoffs::HandoffKind;
use crate::agent_queue::AgentQueueKind;
use crate::agent_states::AgentStateKind;
use crate::applied_reports::AppliedKind;
use crate::executions::RecordedExecutionKind;
use crate::journal::bound::ReachedKind;
use crate::kinds::OnRemove::Cascade;
use crate::parent_records::ParentKind;
use crate::repositories::{RepositoryKind, table_reference};
use crate::schema::{
    EACH, FieldChange, FieldEdit, LOG, Migration, RecordEdit, Schema, Step, TableReference,
};
use crate::turn_retries::TurnRetryKind;

mod journal_in_log;
mod records;
mod removal_parents;
mod removed_worktrees;
mod repository_records;
mod run_ends;
mod step_numbers;
mod top_level_parents;
mod worktree_records;

/// The core schema.
pub static CORE: Schema = Schema {
    name: "core",
    package: "crates/shoal-store",
    version: SCHEMA_VERSION,
    floor: 435,
    migrations: MIGRATIONS,
    rebuilds: &[445, 446, 449, 460, 464, 476],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        AgentQueueKind::INFO,
        crate::kind_ids::LastIdKind::INFO,
        RepositoryKind::INFO,
        HandoffKind::INFO,
        AppliedKind::INFO,
        ReachedKind::INFO,
        AgentStateKind::INFO,
        TurnRetryKind::INFO,
        RecordedExecutionKind::INFO,
        crate::claims::ClaimsKind::INFO,
        crate::space_records::SpaceKind::INFO,
        crate::workspace_records::WorkspaceKind::INFO,
        ParentKind::INFO,
        crate::space_files::SpaceFileKind::INFO,
        crate::space_files::RemovedFilesKind::INFO,
        crate::removed_spaces::RemovedSpaceKind::INFO,
        crate::thread_numbers::ThreadNumberKind::INFO,
        crate::number_holds::NumberHoldKind::INFO,
    ],
    table_references: TABLE_REFERENCES,
};

/// The version of the core schema this build writes.
pub const SCHEMA_VERSION: i64 = 488;

// Append schema changes in version order, each in `migrations/<version>_<name>.sql`;
// startup recovery belongs in quarantine.
pub(super) const MIGRATIONS: &[Migration] = &[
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
    (447, include_str!("migrations/0447_snapshots.sql"), None),
    (448, include_str!("migrations/0448_demo_records.sql"), None),
    (449, include_str!("migrations/0449_ci_job_tasks.sql"), None),
    (
        450,
        include_str!("migrations/0450_no_carried_reviews.sql"),
        Some(Step::Fields(&[FieldEdit::drop(
            "removed_spaces",
            "record",
            &["pending_review"],
        )])),
    ),
    (
        451,
        include_str!("migrations/0451_no_free_space_number.sql"),
        None,
    ),
    (
        452,
        include_str!("migrations/0452_step_numbers.sql"),
        Some(Step::Before(step_numbers::number_steps)),
    ),
    (453, include_str!("migrations/0453_last_ids.sql"), None),
    (
        454,
        include_str!("migrations/0454_skip_queue_permission.sql"),
        Some(Step::Fields(SKIP_QUEUE_FIELDS)),
    ),
    (
        455,
        include_str!("migrations/0455_moved_sequences.sql"),
        None,
    ),
    (
        456,
        include_str!("migrations/0456_space_number_holds.sql"),
        None,
    ),
    (
        457,
        include_str!("migrations/0457_simulator_records.sql"),
        None,
    ),
    (
        458,
        include_str!("migrations/0458_removed_worktrees.sql"),
        Some(Step::Before(removed_worktrees::nest_worktrees)),
    ),
    (
        459,
        include_str!("migrations/0459_ready_mark_triggers.sql"),
        None,
    ),
    (
        460,
        include_str!("migrations/0460_repository_records.sql"),
        Some(Step::Before(repository_records::move_into_records)),
    ),
    (
        461,
        include_str!("migrations/0461_own_tables_in_records.sql"),
        Some(Step::Before(records::move_into_records)),
    ),
    (
        462,
        include_str!("migrations/0462_worktree_numbers.sql"),
        None,
    ),
    (
        463,
        include_str!("migrations/0463_completion_trigger.sql"),
        None,
    ),
    (
        464,
        include_str!("migrations/0464_usage_class.sql"),
        Some(Step::After(insert_usage_dictionary)),
    ),
    (
        465,
        include_str!("migrations/0465_no_blocker_recordings.sql"),
        Some(Step::Fields(BLOCKER_RECORDING_FIELDS)),
    ),
    (
        466,
        include_str!("migrations/0466_turn_records.sql"),
        Some(Step::Before(records::move_turns_into_records)),
    ),
    (
        467,
        include_str!("migrations/0467_execution_records.sql"),
        Some(Step::Before(records::move_executions)),
    ),
    (
        468,
        include_str!("migrations/0468_trigger_firings.sql"),
        Some(Step::Fields(TRIGGER_FIRING_FIELDS)),
    ),
    (469, include_str!("migrations/0469_family_events.sql"), None),
    (
        470,
        include_str!("migrations/0470_parent_records.sql"),
        Some(Step::Before(records::move_parent_links)),
    ),
    (
        471,
        include_str!("migrations/0471_run_ends.sql"),
        Some(Step::Before(run_ends::name_run_ends)),
    ),
    (
        472,
        include_str!("migrations/0472_setup_mode.sql"),
        Some(Step::Fields(SETUP_MODE_FIELDS)),
    ),
    (
        473,
        include_str!("migrations/0473_setup_mode_records.sql"),
        Some(Step::Records(SETUP_MODE_RECORDS)),
    ),
    (
        474,
        include_str!("migrations/0474_space_records.sql"),
        Some(Step::Before(records::move_spaces)),
    ),
    (
        475,
        include_str!("migrations/0475_workspace_events.sql"),
        None,
    ),
    (
        476,
        include_str!("migrations/0476_queue_space_references.sql"),
        None,
    ),
    (
        477,
        include_str!("migrations/0477_file_records.sql"),
        Some(Step::Before(records::move_space_files)),
    ),
    (
        478,
        include_str!("migrations/0478_removed_space_records.sql"),
        Some(Step::Before(records::move_removed_spaces)),
    ),
    (
        479,
        include_str!("migrations/0479_queue_records.sql"),
        Some(Step::Before(records::move_queue)),
    ),
    (
        480,
        include_str!("migrations/0480_worktree_records.sql"),
        Some(Step::After(worktree_records::name_worktrees)),
    ),
    (
        481,
        include_str!("migrations/0481_top_level_parents.sql"),
        Some(Step::Before(top_level_parents::link_spaces)),
    ),
    (
        482,
        include_str!("migrations/0482_removal_parents.sql"),
        Some(Step::Fields(&[FieldEdit::insert(
            "removed_spaces",
            "record",
            &["parent"],
            r#"{"id":"00000000-0000-0000-0000-000000000000","name":"user"}"#,
        )])),
    ),
    (
        483,
        include_str!("migrations/0483_thread_numbers.sql"),
        Some(Step::Before(records::move_thread_numbers)),
    ),
    (
        484,
        include_str!("migrations/0484_base_worktrees.sql"),
        Some(Step::Records(BASE_WORKTREE_RECORDS)),
    ),
    (
        485,
        include_str!("migrations/0485_worktree_checkpoints.sql"),
        Some(Step::Fields(&[FieldEdit::rename(
            "removed_spaces",
            "record",
            &["worktree", "checkpoint", "workspace_id"],
            "worktree_id",
        )])),
    ),
    (
        486,
        include_str!("migrations/0486_number_hold_records.sql"),
        Some(Step::Before(records::move_number_holds)),
    ),
    (
        487,
        include_str!("migrations/0487_journal_forgotten.sql"),
        None,
    ),
    (
        488,
        include_str!("migrations/0488_no_file_tables.sql"),
        None,
    ),
];

/// Store the shipped dictionaries of usage, which the log keeps from
/// migration 464.
fn insert_usage_dictionary(db: &rusqlite::Connection) -> anyhow::Result<()> {
    crate::log::dictionaries::insert_shipped_of(db, &[crate::log::EntryClass::Usage])
}

/// The columns of core's tables that name a repository's or a space's
/// record.
const TABLE_REFERENCES: &[TableReference] = &[
    table_reference("removed_spaces", "repository_id", Cascade),
    table_reference("spaces", "repository_id", Cascade),
];

/// The firing a trigger's launch names, which a launch kept before then
/// takes from its trigger's name.
const TRIGGER_FIRING_FIELDS: &[FieldEdit] = &[
    FieldEdit::copy(
        "removed_spaces",
        "record",
        &["launch", "launch", "source", "firing"],
        "name",
    ),
    FieldEdit::copy(LOG, "journal", &["agent", "source", "firing"], "name"),
];

/// The `setup` mode, as `worker` in the records of a workspace with a
/// repository, where `repo setup` started it, and as `configure` in the
/// others, the chats without one that `config setup` started.
const SETUP_MODE_FIELDS: &[FieldEdit] = &[
    FieldEdit::value("spaces", "record", &["mode"], "setup", "worker").only(HAS_REPOSITORY),
    FieldEdit::value("spaces", "record", &["mode"], "setup", "configure"),
    FieldEdit::value("workspaces", "pending_plan", &["mode"], "setup", "worker"),
    FieldEdit::value("removed_spaces", "record", &["mode"], "setup", "worker").only(HAS_REPOSITORY),
    FieldEdit::value("removed_spaces", "record", &["mode"], "setup", "configure"),
    FieldEdit::value("removed_spaces", "record", REMOVED_AGENT, "setup", "worker")
        .only(HAS_REPOSITORY),
    FieldEdit::value(
        "removed_spaces",
        "record",
        REMOVED_AGENT,
        "setup",
        "configure",
    ),
    FieldEdit::value(
        "removed_spaces",
        "record",
        REMOVED_SESSION,
        "setup",
        "worker",
    )
    .only(HAS_REPOSITORY),
    FieldEdit::value(
        "removed_spaces",
        "record",
        REMOVED_SESSION,
        "setup",
        "configure",
    ),
    FieldEdit::value(
        "removed_spaces",
        "record",
        REMOVED_LAUNCH,
        "setup",
        "worker",
    )
    .only(HAS_REPOSITORY),
    FieldEdit::value(
        "removed_spaces",
        "record",
        REMOVED_LAUNCH,
        "setup",
        "configure",
    ),
];

/// The `setup` mode in the records of executions as `worker`: they keep no
/// trace of whether their space has a worktree, and `worker` widens no
/// permission of a workspace's agent, as `configure` would.
const SETUP_MODE_RECORDS: &[RecordEdit] = &[RecordEdit::Field {
    kind: "executions",
    path: &["mode"],
    change: FieldChange::Value {
        from: "setup",
        to: "worker",
    },
}];

/// The base of each worktree record, which names a worktree.
const BASE_WORKTREE_RECORDS: &[RecordEdit] = &[RecordEdit::Field {
    kind: "workspaces",
    path: &["base_workspace_id"],
    change: FieldChange::Rename("base_worktree_id"),
}];

const HAS_REPOSITORY: &str = "repository_id IS NOT NULL";
const REMOVED_AGENT: &[&str] = &["agents", EACH, "record", "mode"];
const REMOVED_SESSION: &[&str] = &["last_sessions", EACH, "mode"];
const REMOVED_LAUNCH: &[&str] = &["launch", "launch", "mode"];

/// The `limits` permission, named `skip_queue`, in each core record that
/// holds permissions.
const SKIP_QUEUE_FIELDS: &[FieldEdit] = &[
    FieldEdit::rename("spaces", "narrowing", &["limits"], "skip_queue"),
    FieldEdit::rename(
        "executions",
        "record",
        &["narrowing", "limits"],
        "skip_queue",
    ),
    FieldEdit::rename(
        "removed_spaces",
        "record",
        &["agents", EACH, "record", "narrowing", "limits"],
        "skip_queue",
    ),
    FieldEdit::rename(
        "removed_spaces",
        "record",
        &["chat", "narrowing", "limits"],
        "skip_queue",
    ),
    FieldEdit::rename(
        "removed_spaces",
        "record",
        &["last_sessions", EACH, "narrowing", "limits"],
        "skip_queue",
    ),
    FieldEdit::rename(
        "removed_spaces",
        "record",
        &["launch", "launch", "narrowing", "limits"],
        "skip_queue",
    ),
    FieldEdit::rename(
        "space_operations",
        "record",
        &["carrying", "taking", "narrowing", "limits"],
        "skip_queue",
    ),
    FieldEdit::rename(
        "space_operations",
        "record",
        &["chat", "narrowing", "limits"],
        "skip_queue",
    ),
    FieldEdit::rename(
        "space_operations",
        "record",
        &["taking", "narrowing", "limits"],
        "skip_queue",
    ),
];

/// The workspace a chat ran in, which the records of a removed chat and of
/// a converting one no longer keep, since a space only reads another's
/// worktree.
const SPACE_READS_FIELDS: &[FieldEdit] = &[
    FieldEdit::drop("removed_spaces", "record", &["chat", "workspace"]),
    FieldEdit::drop("space_operations", "record", &["chat", "within_id"]),
];

/// Where the forge showed a space's blocker, which the journal's blocker
/// and progress events no longer keep.
const BLOCKER_RECORDING_FIELDS: &[FieldEdit] = &[
    FieldEdit::drop(LOG, "journal", &["blocker", "recorded"]),
    FieldEdit::drop(LOG, "journal", &["progress", "blockers", EACH, "recorded"]),
    FieldEdit::drop(
        LOG,
        "journal",
        &["progress", "steps", EACH, "blockers", EACH, "recorded"],
    ),
];

#[cfg(test)]
mod tests;
