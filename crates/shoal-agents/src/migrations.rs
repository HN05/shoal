//! The agents schema: the record kinds and tables of `shoal-agents` that
//! only it and the daemon use, with the migrations that bring an older
//! database to this build's version. They live apart from the rest of the subsystem so
//! that two changes that each add a migration conflict here.
use crate::queue::store::record::QueuedEntryKind;
use crate::queue::waits::store::RecordedWaitKind;
use shoal_store::schema::{FieldChange, FieldEdit, Migration, RecordEdit, Schema, Step};

use crate::agent_operations::AgentOperations;
use crate::caffeine::CaffeineKind;
use crate::control::stops::StopKind;
use crate::engagement::{EngagementKind, ReplyKind};
use crate::executions::registrations::RegistrationKind;
use crate::executions::stop_requests::StopRequestKind;
use crate::idle_wakes::sleep::SleepKind;
use crate::oom_kills::KillKind;
use crate::outside_memory::OriginKind;
use crate::pause::PauseKind;
use crate::place_watchers::WatchKind;
use crate::places::OwnedKind;
use crate::queue::blockers::records::BlockerRecordKind;
use crate::queue::failures::stored::FailedLaunchKind;
use crate::queue::firings::FiringKind;
use crate::queue::started::StartedKind;
use crate::saved_agents::rows::SavedWorkKind;
use crate::saved_agents::sessions::SessionKind;
use crate::sessions::pending::CloseKind;
use crate::subagents::{RequestKind, SubagentKind};
use crate::trust::EnvironmentKind;
use crate::turn_retry::ResetKind;
use crate::turn_retry::store::RetryKind;
use crate::turn_retry::unretried::UnretriedKind;
use crate::turn_state::store::{StateKind, TurnKind};
use crate::wake_timers::TimerKind;

mod records;
mod setup_mode;

/// The agents schema.
pub static SCHEMA: Schema = Schema {
    name: "agents",
    package: "crates/shoal-agents",
    version: 33,
    floor: 11,
    migrations: MIGRATIONS,
    rebuilds: &[19],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        RecordedWaitKind::INFO,
        QueuedEntryKind::INFO,
        PauseKind::INFO,
        CaffeineKind::INFO,
        StartedKind::INFO,
        FiringKind::INFO,
        CloseKind::INFO,
        EnvironmentKind::INFO,
        SleepKind::INFO,
        TimerKind::INFO,
        EngagementKind::INFO,
        ReplyKind::INFO,
        KillKind::INFO,
        OwnedKind::INFO,
        WatchKind::INFO,
        RegistrationKind::INFO,
        StopRequestKind::INFO,
        StopKind::INFO,
        SubagentKind::INFO,
        RequestKind::INFO,
        ResetKind::INFO,
        UnretriedKind::INFO,
        AgentOperations::INFO,
        StateKind::INFO,
        TurnKind::INFO,
        RetryKind::INFO,
        BlockerRecordKind::INFO,
        FailedLaunchKind::INFO,
        SavedWorkKind::INFO,
        SessionKind::INFO,
        OriginKind::INFO,
    ],
    table_references: &[],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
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
    (
        14,
        include_str!("migrations/0014_no_saved_file_imports.sql"),
        None,
    ),
    (15, include_str!("migrations/0015_queue_waits.sql"), None),
    (
        16,
        include_str!("migrations/0016_skip_queue_permission.sql"),
        Some(Step::Fields(&[
            FieldEdit::rename(
                "agent_operations",
                "record",
                &["restart", "change", "set", "limits"],
                "skip_queue",
            ),
            FieldEdit::value(
                "agent_operations",
                "record",
                &["restart", "change", "dropped"],
                "limits",
                "skip_queue",
            ),
            FieldEdit::rename(
                "saved_work",
                "record",
                &["narrowing", "limits"],
                "skip_queue",
            ),
            FieldEdit::rename(
                "queue_entries",
                "record",
                &["narrowing", "limits"],
                "skip_queue",
            ),
            FieldEdit::rename("failed_launches", "narrowing", &["limits"], "skip_queue"),
        ])),
    ),
    (
        17,
        include_str!("migrations/0017_turn_retry_limits.sql"),
        None,
    ),
    (
        18,
        include_str!("migrations/0018_no_blocker_bases.sql"),
        Some(Step::Fields(&[FieldEdit::drop(
            "queue_entries",
            "record",
            &["entry", "base_branch"],
        )])),
    ),
    (
        19,
        include_str!("migrations/0019_repository_references.sql"),
        None,
    ),
    (
        20,
        include_str!("migrations/0020_machine_records.sql"),
        Some(Step::Before(records::machine::move_into_records)),
    ),
    (
        21,
        include_str!("migrations/0021_space_records.sql"),
        Some(Step::Before(records::spaces::move_into_records)),
    ),
    (
        22,
        include_str!("migrations/0022_execution_records.sql"),
        Some(Step::Before(records::executions::move_into_records)),
    ),
    (
        23,
        include_str!("migrations/0023_operation_records.sql"),
        Some(Step::Before(records::operations::move_into_records)),
    ),
    (
        24,
        include_str!("migrations/0024_no_first_seed_builds.sql"),
        Some(Step::Fields(&[FieldEdit::drop(
            "queue_waits",
            "record",
            &["rank", "first"],
        )])),
    ),
    (
        25,
        include_str!("migrations/0025_turn_records.sql"),
        Some(Step::Before(records::turns::move_into_records)),
    ),
    (
        26,
        include_str!("migrations/0026_queue_records.sql"),
        Some(Step::Before(records::queue::move_into_records)),
    ),
    (
        27,
        include_str!("migrations/0027_saved_records.sql"),
        Some(Step::Before(records::saved::move_into_records)),
    ),
    (
        28,
        include_str!("migrations/0028_trigger_firings.sql"),
        Some(Step::Fields(&[FieldEdit::copy(
            "queue_entries",
            "record",
            &["source", "firing"],
            "name",
        )])),
    ),
    (
        29,
        include_str!("migrations/0029_failed_trigger_firings.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "failed_launches",
            path: &["source", "firing"],
            change: FieldChange::Copy("name"),
        }])),
    ),
    (
        30,
        include_str!("migrations/0030_setup_mode.sql"),
        Some(Step::Fields(SETUP_MODE_FIELDS)),
    ),
    (
        31,
        include_str!("migrations/0031_setup_mode_records.sql"),
        Some(Step::Records(SETUP_MODE_RECORDS)),
    ),
    (
        32,
        include_str!("migrations/0032_wait_records.sql"),
        Some(Step::Before(records::waits::move_into_records)),
    ),
    (
        33,
        include_str!("migrations/0033_entry_records.sql"),
        Some(Step::Before(records::entries::move_into_records)),
    ),
];

/// The `setup` mode, as `worker` in the records of an agent of a
/// workspace with a repository, where `repo setup` started it, and as
/// `configure` in the others, the chats without one that `config setup`
/// started.
const SETUP_MODE_FIELDS: &[FieldEdit] = &[
    FieldEdit::value(
        "queue_entries",
        "record",
        &["entry", "mode"],
        "setup",
        "worker",
    )
    .only("entry_id IN (SELECT id FROM agent_queue WHERE repository_id IS NOT NULL)"),
    FieldEdit::value(
        "queue_entries",
        "record",
        &["entry", "mode"],
        "setup",
        "configure",
    ),
];

/// The `setup` mode in the records the agents schema moved out of its
/// tables: a failed launch's by the repository it keeps, and saved work's as
/// `worker`, since it keeps no trace of whether its space has a worktree and
/// `worker` widens no permission of a workspace's agent, as `configure`
/// would.
const SETUP_MODE_RECORDS: &[RecordEdit] = &[
    RecordEdit::Rewrite {
        kind: "failed_launches",
        rewrite: setup_mode::failed_launch,
    },
    RecordEdit::Field {
        kind: "saved_work",
        path: &["mode"],
        change: FieldChange::Value {
            from: "setup",
            to: "worker",
        },
    },
];

#[cfg(test)]
mod tests;
