//! The agents schema: the record kinds and tables of `shoal-agents` that
//! only it and the daemon use, with the migrations that bring an older
//! database to this build's version. They live apart from the rest of the subsystem so
//! that two changes that each add a migration conflict here.
use crate::queue::store::record::QueuedEntryKind;
use crate::queue::waits::store::RecordedWaitKind;
use shoal_store::schema::{FieldChange, FieldEdit, Migration, RecordEdit, Schema, Step};

use crate::agent_operations::AgentOperations;
use crate::agent_settings::SettingsKind;
use crate::cache_claims::ClaimedKind;
use crate::caffeine::CaffeineKind;
use crate::control::stops::StopKind;
use crate::engagement::{EngagementKind, ReplyKind};
use crate::executions::registrations::RegistrationKind;
use crate::executions::stop_requests::StopRequestKind;
use crate::first_turns::{EmptyPromptKind, UnturnedRestoreKind};
use crate::handed_runs::RunKind;
use crate::idle_wakes::sleep::SleepKind;
use crate::measurements::MeasuredKind;
use crate::oom_kills::KillKind;
use crate::outside_memory::OriginKind;
use crate::overload::overruns::OverrunKind;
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

mod ci_labels;
mod records;
mod seed_waits;
mod setup_mode;

/// The agents schema.
pub static SCHEMA: Schema = Schema {
    name: "agents",
    package: "crates/shoal-agents",
    version: 40,
    floor: 19,
    migrations: MIGRATIONS,
    rebuilds: &[],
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
        EmptyPromptKind::INFO,
        UnturnedRestoreKind::INFO,
        OriginKind::INFO,
        OverrunKind::INFO,
        MeasuredKind::INFO,
        RunKind::INFO,
        SettingsKind::INFO,
        ClaimedKind::INFO,
    ],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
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
    (
        34,
        include_str!("migrations/0034_no_cpu_stops.sql"),
        Some(Step::Records(CPU_STOP_RECORDS)),
    ),
    (
        35,
        include_str!("migrations/0035_always_awake.sql"),
        Some(Step::Records(ALWAYS_AWAKE_RECORDS)),
    ),
    (
        36,
        include_str!("migrations/0036_no_user_restores.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "queue_entries",
            path: &["queued", "by_user"],
            change: FieldChange::Drop,
        }])),
    ),
    (
        37,
        include_str!("migrations/0037_seed_waits_by_cache.sql"),
        Some(Step::Records(&[RecordEdit::Rewrite {
            kind: "queue_waits",
            rewrite: seed_waits::forget_repository_seed_build,
        }])),
    ),
    (
        38,
        include_str!("migrations/0038_no_user_holds.sql"),
        Some(Step::Records(USER_HOLDS_RECORDS)),
    ),
    (
        39,
        include_str!("migrations/0039_stops_without_handovers.sql"),
        Some(Step::Records(&[RecordEdit::Field {
            kind: "execution_stop_requests",
            path: &["handovers_held"],
            change: FieldChange::Drop,
        }])),
    ),
    (
        40,
        include_str!("migrations/0040_ci_wait_labels.sql"),
        Some(Step::Records(&[RecordEdit::Rewrite {
            kind: "queue_waits",
            rewrite: ci_labels::forget_unlabelled_run,
        }])),
    ),
];

/// A caffeine of the level `on`, which became `always`.
const ALWAYS_AWAKE_RECORDS: &[RecordEdit] = &[RecordEdit::Field {
    kind: "machine_caffeine",
    path: &["level"],
    change: FieldChange::Value {
        from: "on",
        to: "always",
    },
}];

/// The load of each stop cause CPU protection recorded, at the top or
/// within an unrecorded stop or a CI job's rerun, as memory.
const CPU_STOP_RECORDS: &[RecordEdit] = &[
    memory_load("agent_stops", &["cause", "load"]),
    memory_load("agent_stops", &["cause", "cause", "load"]),
    memory_load("execution_stop_requests", &["cause", "load"]),
    memory_load("execution_stop_requests", &["cause", "cause", "load"]),
    memory_load("queue_entries", &["queued", "entry", "cause", "load"]),
    memory_load(
        "queue_entries",
        &["queued", "entry", "cause", "cause", "load"],
    ),
    memory_load("saved_work", &["cause", "load"]),
    memory_load("saved_work", &["cause", "cause", "load"]),
];

const fn memory_load(kind: &'static str, path: &'static [&'static str]) -> RecordEdit {
    let change = FieldChange::Value {
        from: "cpu",
        to: "memory",
    };
    RecordEdit::Field { kind, path, change }
}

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

/// The narrowings of agents and the permission changes of restarts, without
/// the `user_holds` permission.
const USER_HOLDS_RECORDS: &[RecordEdit] = &[
    without_key("queue_entries", &["queued", "narrowing", "user_holds"]),
    without_key("failed_launches", &["narrowing", "user_holds"]),
    without_key("saved_work", &["narrowing", "user_holds"]),
    without_key(
        "agent_operations",
        &["record", "restart", "change", "set", "user_holds"],
    ),
    RecordEdit::Field {
        kind: "agent_operations",
        path: &["record", "restart", "change", "dropped"],
        change: FieldChange::Remove("user_holds"),
    },
];

const fn without_key(kind: &'static str, path: &'static [&'static str]) -> RecordEdit {
    let change = FieldChange::Drop;
    RecordEdit::Field { kind, path, change }
}

#[cfg(test)]
mod tests;
