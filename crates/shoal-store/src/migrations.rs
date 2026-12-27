//! The migrations live apart from the rest of the store so that two
//! changes that each add a migration conflict here.
use crate::agent_handoffs::HandoffKind;
use crate::agent_queue::AgentQueueKind;
use crate::agent_states::AgentStateKind;
use crate::applied_reports::AppliedKind;
use crate::executions::RecordedExecutionKind;
use crate::journal::bound::ReachedKind;
use crate::parent_records::ParentKind;
use crate::repositories::RepositoryKind;
use crate::schema::{EACH, FieldChange, FieldEdit, LOG, Migration, RecordEdit, Schema, Step};
use crate::turn_retries::TurnRetryKind;

mod journal_retention;
mod records;
mod run_ends;
mod top_level_parents;
mod worktree_records;

pub static CORE: Schema = Schema {
    name: "core",
    package: "crates/shoal-store",
    version: SCHEMA_VERSION,
    floor: 461,
    migrations: MIGRATIONS,
    rebuilds: &[464, 476],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        AgentQueueKind::INFO,
        crate::kind_ids::LastIdKind::INFO,
        RepositoryKind::INFO,
        HandoffKind::INFO,
        AppliedKind::INFO,
        ReachedKind::INFO,
        crate::journal::retention::RetentionKind::INFO,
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
        crate::removed_spaces::CompletedRemovalKind::INFO,
        crate::thread_numbers::ThreadNumberKind::INFO,
        crate::number_holds::NumberHoldKind::INFO,
    ],
};

pub const SCHEMA_VERSION: i64 = 494;

// Append schema changes in version order, each in `migrations/<version>_<name>.sql`;
// startup recovery belongs in quarantine.
pub(super) const MIGRATIONS: &[Migration] = &[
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
    (
        489,
        include_str!("migrations/0489_journal_retention.sql"),
        Some(Step::Before(journal_retention::record_deletions)),
    ),
    (
        490,
        include_str!("migrations/0490_drop_migrated_tables.sql"),
        None,
    ),
    (
        491,
        include_str!("migrations/0491_no_cpu_stops.sql"),
        Some(Step::Fields(CPU_STOP_FIELDS)),
    ),
    (
        492,
        include_str!("migrations/0492_execution_worktrees.sql"),
        Some(Step::Before(worktree_records::name_execution_worktrees)),
    ),
    (
        493,
        include_str!("migrations/0493_no_user_holds.sql"),
        Some(Step::Fields(USER_HOLDS_FIELDS)),
    ),
    (
        494,
        include_str!("migrations/0494_no_user_holds_records.sql"),
        Some(Step::Records(USER_HOLDS_RECORDS)),
    ),
];

/// The log keeps them from migration 464.
fn insert_usage_dictionary(db: &rusqlite::Connection) -> anyhow::Result<()> {
    crate::log::dictionaries::insert_shipped_of(db, &[crate::log::EntryClass::Usage])
}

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

/// The load of each stop cause CPU protection recorded, at the top or
/// within an unrecorded stop or a CI job's rerun, as memory.
const CPU_STOP_FIELDS: &[FieldEdit] = &[
    memory_load(LOG, "journal", &["agent", "cause", "load"]),
    memory_load(LOG, "journal", &["agent", "cause", "cause", "load"]),
    memory_load(
        "removed_spaces",
        "record",
        &["agents", EACH, "record", "cause", "load"],
    ),
    memory_load(
        "removed_spaces",
        "record",
        &["agents", EACH, "record", "cause", "cause", "load"],
    ),
    memory_load(
        "removed_spaces",
        "record",
        &["last_sessions", EACH, "stop", "cause", "load"],
    ),
    memory_load(
        "removed_spaces",
        "record",
        &["last_sessions", EACH, "stop", "cause", "cause", "load"],
    ),
];

const fn memory_load(
    table: &'static str,
    column: &'static str,
    path: &'static [&'static str],
) -> FieldEdit {
    FieldEdit::value(table, column, path, "cpu", "memory")
}

/// The narrowings of agents, and what vouched callers hold and were granted,
/// without the `user_holds` permission.
const USER_HOLDS_FIELDS: &[FieldEdit] = &[
    FieldEdit::drop("removed_spaces", "record", &["narrowing", "user_holds"]),
    FieldEdit::drop(
        "removed_spaces",
        "record",
        &["agents", EACH, "record", "narrowing", "user_holds"],
    ),
    FieldEdit::drop(
        "removed_spaces",
        "record",
        &["last_sessions", EACH, "narrowing", "user_holds"],
    ),
    FieldEdit::drop(
        "removed_spaces",
        "record",
        &["launch", "launch", "narrowing", "user_holds"],
    ),
    FieldEdit::drop(
        "space_operations",
        "record",
        &["chat", "narrowing", "user_holds"],
    ),
    FieldEdit::drop(
        "space_operations",
        "record",
        &["taking", "narrowing", "user_holds"],
    ),
    FieldEdit::drop(
        "space_operations",
        "record",
        &["vouched", "permissions", "user_holds"],
    ),
    FieldEdit::drop(
        "space_operations",
        "record",
        &["vouched", "chat_modes", EACH, "given", "user_holds"],
    ),
    FieldEdit {
        table: "space_operations",
        column: "record",
        path: &["vouched", "granted", "key"],
        change: FieldChange::Remove("user_holds"),
        rows: None,
    },
    FieldEdit::drop(
        "space_operations",
        "record",
        &["steps", "agent", "narrowing", "user_holds"],
    ),
    FieldEdit::drop(
        "space_operations",
        "record",
        &["steps", "waiting", "narrowing", "user_holds"],
    ),
];

/// The same in the narrowings of the records core keeps.
const USER_HOLDS_RECORDS: &[RecordEdit] = &[
    without_key("executions", &["narrowing", "user_holds"]),
    without_key("spaces", &["narrowing", "user_holds"]),
];

const fn without_key(kind: &'static str, path: &'static [&'static str]) -> RecordEdit {
    let change = FieldChange::Drop;
    RecordEdit::Field { kind, path, change }
}

#[cfg(test)]
mod tests;
