//! Shoal's daemon, which the `shoal` command runs as `shoal daemon run`.
// Proving `Send` for the background tasks the daemon spawns, such as the
// cleanup sweep, which nests every subsystem's futures, can pass the
// default limit of 128 depending on the order rustc evaluates the types in.
#![recursion_limit = "256"]
// Each function with drop cleanup names Rust's personality routine, which
// compact unwind cannot encode, so its unwind info stays in __eh_frame. This
// crate's test binary, which holds every subsystem and its tests, outgrows
// the 16 MB compact unwind can point into, and ld warns that unwinding past
// it is slower. `.cargo/config.toml` keeps the rest of __eh_frame small.
#![cfg_attr(
    all(test, target_vendor = "apple"),
    allow(
        linker_messages,
        reason = "ld warns about unwind info outside compact unwind's reach"
    )
)]

mod daemon;
#[cfg(test)]
mod specs;

#[cfg(test)]
use shoal_core::reviews;
#[cfg(any(test, feature = "test-support"))]
use shoal_core::test_support;
#[cfg(test)]
use shoal_core::{agents, launches, presets, tmp_dirs};
use shoal_core::{
    caches, config, config_file, daemon_handoff, env, executable_link, execution, fsutil, hooks,
    installed, paths, process, profile, refusal, releases, removal, repository, service,
    shoal_dirs, tools, transfer, workers,
};
use shoal_forge_types as forge;
use shoal_git as git;
use shoal_protocol::time;
#[cfg(test)]
use shoal_protocol::validate;
use shoal_protocol::{agent, demos, model, protocol, state};
use shoal_terminal as terminal;
use shoal_terminal::sessions;

/// A daemon on the socket of a temporary state directory, which other
/// crates' tests connect to the way the CLI and apps do, with the fixtures
/// they read.
#[cfg(feature = "test-support")]
pub mod test_daemon {
    pub use crate::daemon::alerts::Outgoing;
    pub use crate::daemon::approvals::ApprovalRequestExt;
    pub use crate::daemon::disk::Monitor as DiskMonitor;
    pub use crate::daemon::links::proposals::{link_item, link_space, store_issue_proposal};
    pub use crate::daemon::links::wait::test_support::{
        comment_on_watched_pr, conflict_on_watched_pr,
    };
    pub use crate::daemon::overload::Pressure;
    pub use crate::daemon::queued_starts::fake::STARTED as STARTED_QUEUED;
    pub use crate::daemon::scope::{Access, Caller};
    pub use crate::daemon::test_daemon::TestDaemon;
    pub use crate::daemon::test_support::{
        chat_launches, configure, export_moving, move_worker, overload,
    };
    pub use crate::daemon::{
        Manager, Workers, executions::StopRequest, stopped_work::PermissionTargets,
    };
    pub use shoal_agents::failed_wakes::Waiting as FailedWakes;
    pub use shoal_daemon_base::operations::fake;
    pub use shoal_spaces::preparations::under_way as preparation_under_way;
}

/// Run the daemon in this process, given its state, the environment it
/// inherited, whether its service manager started it, the handoff from the
/// daemon it replaces and the CLI's generator of its Python modules.
pub async fn run(
    paths: paths::Paths,
    inherited: shoal_core::env::Environment,
    managed: bool,
    handoff: Option<daemon_handoff::Handoff>,
    python: shoal_core::python::GenerateCommands,
) -> anyhow::Result<()> {
    daemon::run(paths, inherited, managed, handoff, python).await
}

/// The version of the state this build's daemon writes.
pub fn state_version() -> i64 {
    shoal_store::state_version(daemon::schemas::SCHEMAS)
}

#[cfg(test)]
mod helper_tests {
    shoal_core::helper_tests!();
}
#[cfg(test)]
shoal_core::prepare_test_process!();
