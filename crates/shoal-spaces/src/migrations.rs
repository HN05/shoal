//! The spaces schema: the tables of `shoal-spaces` that only it and the
//! daemon use, with the migrations that bring an older database to this
//! build's version. They live apart from the rest of the subsystem so
//! that two changes that each add a migration conflict here.
use shoal_store::schema::{EACH, FieldChange, Migration, RecordEdit, Schema, Step};

use crate::accesses::records::AccessKind;
use crate::chat_marks::MarkKind;
use crate::cleanup::grace::GraceKind;
use crate::holds::records::HoldKind;
use crate::progress::blocker_sections::queue::QueuedKind;
use crate::progress::issue_blockers::lines::IssueLineKind;
use crate::progress::rows::ProgressKind;
use crate::ready_marks::ReviewKind;
use crate::removed_operations::RemovedOperations;
use crate::restore::records::RemovalKind;
use crate::space_operations::SpaceOperations;
use crate::spaces::done::rows::CompletionKind;
use crate::spaces::export::records::taken::TakenKind;
use crate::spaces::export::staying::moved::MovedKind;
use crate::spaces::priority::PriorityKind;
use crate::starts::waiting::records::WaitingKind;
use crate::workspace::IntentKind;
use crate::workspace::checkpoints::numbers::NumberingKind;
use crate::workspace::checkpoints::rows::CheckpointKind;
use crate::workspace::conflicts::between_spaces::reported::PairKind;
use crate::workspace::conflicts::recorded::CheckKind;
use crate::workspace::creation::pending::rows::PendingPlanKind;
use crate::workspace::kept_branches::records::KeptKind;
use crate::workspace::merge::records::rows::MergeKind;

mod conversion_carrying;
mod records;
mod set_marks;
mod space_blockers;

/// The spaces schema.
pub static SCHEMA: Schema = Schema {
    name: "spaces",
    package: "crates/shoal-spaces",
    version: 47,
    floor: 25,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        GraceKind::INFO,
        NumberingKind::INFO,
        MarkKind::INFO,
        QueuedKind::INFO,
        PairKind::INFO,
        PriorityKind::INFO,
        HoldKind::INFO,
        KeptKind::INFO,
        CheckKind::INFO,
        MovedKind::INFO,
        ProgressKind::INFO,
        WaitingKind::INFO,
        RemovedOperations::INFO,
        MergeKind::INFO,
        CheckpointKind::INFO,
        AccessKind::INFO,
        IntentKind::INFO,
        ReviewKind::INFO,
        SpaceOperations::INFO,
        TakenKind::INFO,
        IssueLineKind::INFO,
        CompletionKind::INFO,
        PendingPlanKind::INFO,
        RemovalKind::INFO,
        crate::worktree_removals::records::RemovedWorktreeKind::INFO,
        crate::lifecycle::started::StartedKind::INFO,
    ],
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
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
    (
        26,
        include_str!("migrations/0026_space_operations.sql"),
        Some(Step::Before(records::move_space_operations)),
    ),
    (
        27,
        include_str!("migrations/0027_worktree_accesses.sql"),
        Some(Step::Before(records::grant_worktree_accesses)),
    ),
    (
        28,
        include_str!("migrations/0028_completion_records.sql"),
        Some(Step::Before(records::move_completions)),
    ),
    (
        29,
        include_str!("migrations/0029_no_blocker_dependencies.sql"),
        Some(Step::Before(space_blockers::forget_dependency_writes)),
    ),
    (
        30,
        include_str!("migrations/0030_no_space_blocker_lines.sql"),
        Some(Step::Before(space_blockers::rewrite_space_blocker_sections)),
    ),
    (
        31,
        include_str!("migrations/0031_no_blocker_recordings.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "space_progress",
            path: &["blockers", EACH, "recorded"],
            change: FieldChange::Drop,
        }])),
    ),
    (
        32,
        include_str!("migrations/0032_skills_permission.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "waiting_preparations",
            path: &["vouched", "permissions", "skills"],
            change: FieldChange::Insert(r#"{"from": "mode", "value": "deny"}"#),
        }])),
    ),
    (
        33,
        include_str!("migrations/0033_trigger_firings.sql"),
        Some(Step::Records(&[
            RecordEdit::Field {
                kind: "waiting_preparations",
                path: &["steps", "agent", "source", "firing"],
                change: FieldChange::Copy("name"),
            },
            RecordEdit::Field {
                kind: "waiting_preparations",
                path: &["steps", "waiting", "source", "firing"],
                change: FieldChange::Copy("name"),
            },
        ])),
    ),
    (
        34,
        include_str!("migrations/0034_coordinator_on_another_machine.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "chat_marks",
            path: &["alert", "recipients", "kind"],
            change: FieldChange::Value {
                from: "above",
                to: "coordinator_on_another_machine",
            },
        }])),
    ),
    (
        35,
        include_str!("migrations/0035_setup_mode.sql"),
        Some(Step::Records(SETUP_MODE_RECORDS)),
    ),
    (
        36,
        include_str!("migrations/0036_pending_plans.sql"),
        Some(Step::Before(records::move_pending_plans)),
    ),
    (
        37,
        include_str!("migrations/0037_removal_records.sql"),
        Some(Step::Before(records::move_removal_records)),
    ),
    (
        38,
        include_str!("migrations/0038_agent_tool_calls.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "waiting_preparations",
            path: &["vouched", "permissions", "agent_tool_calls"],
            change: FieldChange::Insert(r#"{"from": "mode", "value": "direct"}"#),
        }])),
    ),
    (
        39,
        include_str!("migrations/0039_removal_parents.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "removal_records",
            path: &["parent"],
            change: FieldChange::Insert(
                r#"{"id":"00000000-0000-0000-0000-000000000000","name":"user"}"#,
            ),
        }])),
    ),
    (
        40,
        include_str!("migrations/0040_worktree_keys.sql"),
        Some(Step::Records(WORKTREE_KEYS)),
    ),
    (
        41,
        include_str!("migrations/0041_worktree_plans.sql"),
        Some(Step::Records(WORKTREE_PLANS)),
    ),
    (
        42,
        include_str!("migrations/0042_read_store_permission.sql"),
        Some(Step::Records(READ_STORE)),
    ),
    (
        43,
        include_str!("migrations/0043_labels_permission.sql"),
        Some(Step::Records(LABELS_PERMISSION)),
    ),
    (
        44,
        include_str!("migrations/0044_held_worktree_records.sql"),
        Some(Step::Before(records::move_held_worktrees)),
    ),
    (
        45,
        include_str!("migrations/0045_no_cpu_stops.sql"),
        Some(Step::Records(CPU_STOP_RECORDS)),
    ),
    (
        46,
        include_str!("migrations/0046_no_conversion_carrying.sql"),
        Some(Step::Records(&[RecordEdit::Rewrite {
            kind: "space_operations",
            rewrite: conversion_carrying::drop_from_conversions,
        }])),
    ),
    (
        47,
        include_str!("migrations/0047_set_alert_marks.sql"),
        Some(Step::Records(&[RecordEdit::Rewrite {
            kind: "chat_marks",
            rewrite: set_marks::every_agent_as_no_members,
        }])),
    ),
];

/// The load of each stop cause CPU protection recorded for a removed
/// space's agent, at the top or within an unrecorded stop or a CI job's
/// rerun, as memory.
const CPU_STOP_RECORDS: &[RecordEdit] = &[
    memory_load(&["agents", EACH, "record", "cause", "load"]),
    memory_load(&["agents", EACH, "record", "cause", "cause", "load"]),
    memory_load(&["last_sessions", EACH, "stop", "cause", "load"]),
    memory_load(&["last_sessions", EACH, "stop", "cause", "cause", "load"]),
];

const fn memory_load(path: &'static [&'static str]) -> RecordEdit {
    let change = FieldChange::Value {
        from: "cpu",
        to: "memory",
    };
    RecordEdit::Field {
        kind: "removal_records",
        path,
        change,
    }
}

/// The `read_store` permission in the permissions another machine vouched
/// for, as `deny`: before the key, only the user read the store.
const READ_STORE: &[RecordEdit] = &[
    RecordEdit::Field {
        kind: "waiting_preparations",
        path: &["vouched", "permissions", "read_store"],
        change: FieldChange::Insert(r#"{"from": "mode", "value": "deny"}"#),
    },
    RecordEdit::Field {
        kind: "space_operations",
        path: &["record", "vouched", "permissions", "read_store"],
        change: FieldChange::Insert(r#"{"from": "mode", "value": "deny"}"#),
    },
];

/// The `labels` key of what another machine vouched for a held start and
/// for a preparation under way, as `deny`.
const LABELS_PERMISSION: &[RecordEdit] = &[
    RecordEdit::Field {
        kind: "waiting_preparations",
        path: &["vouched", "permissions", "labels"],
        change: FieldChange::Insert(r#"{"from": "mode", "value": "deny"}"#),
    },
    RecordEdit::Field {
        kind: "space_operations",
        path: &["record", "vouched", "permissions", "labels"],
        change: FieldChange::Insert(r#"{"from": "mode", "value": "deny"}"#),
    },
];

/// The worktree each pending plan and waiting preparation prepares, which
/// took its workspace's ID until starts gave worktrees IDs of their own.
const WORKTREE_PLANS: &[RecordEdit] = &[
    worktree_named("pending_plans", &["workspace_id"]),
    RecordEdit::Field {
        kind: "waiting_preparations",
        path: &["worktree_id"],
        change: FieldChange::Copy("workspace_id"),
    },
];

/// The worktree each of these records belongs to, which they named as its
/// workspace.
const WORKTREE_KEYS: &[RecordEdit] = &[
    worktree_named("checkpoints", &["workspace_id"]),
    worktree_named("checkpoint_numbers", &["workspace_id"]),
    worktree_named(
        "removal_records",
        &["worktree", "checkpoint", "workspace_id"],
    ),
    worktree_named("changed_on_both_sides", &["workspace_id"]),
    worktree_named("workspace_renames", &["workspace_id"]),
];

/// The field at `path` of `kind`'s records, renamed `worktree_id`.
const fn worktree_named(kind: &'static str, path: &'static [&'static str]) -> RecordEdit {
    let change = FieldChange::Rename("worktree_id");
    RecordEdit::Field { kind, path, change }
}

/// The `setup` mode, as `worker` for an agent that starts in a workspace,
/// where `repo setup` started it, and as `configure` for one in a chat,
/// where `config setup` did. A preparation readies a workspace, and the
/// modes it carries of the tree of a chat that asked for it from another
/// machine are those of chats without a repository. A conversion to a
/// workspace keeps the chat it was. A hand-over records no kind of space,
/// and takes `worker`, which widens no permission of a workspace's agent, as
/// `configure` would.
const SETUP_MODE_RECORDS: &[RecordEdit] = &[
    setup_as(
        "waiting_preparations",
        &["steps", "agent", "mode"],
        "worker",
    ),
    setup_as(
        "waiting_preparations",
        &["vouched", "chat_modes", EACH, "mode"],
        "configure",
    ),
    setup_as("space_operations", &["record", "mode"], "worker"),
    setup_as(
        "space_operations",
        &["record", "carrying", "taking", "mode"],
        "worker",
    ),
    setup_as("space_operations", &["record", "chat", "mode"], "configure"),
    setup_as("space_operations", &["record", "taking", "mode"], "worker"),
];

/// The `setup` mode at `path` of `kind`'s records, renamed `to`.
const fn setup_as(
    kind: &'static str,
    path: &'static [&'static str],
    to: &'static str,
) -> RecordEdit {
    let change = FieldChange::Value { from: "setup", to };
    RecordEdit::Field { kind, path, change }
}

#[cfg(test)]
mod tests;
