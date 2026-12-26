//! The code the CLI and the daemon share: agents, executions, processes and
//! the rest of what both reach.

#[macro_use]
pub mod stdout;

pub mod accounts;
pub mod agent_tiers;
pub mod agents;
pub mod ai;
pub mod backoff;
pub mod build;
pub mod build_tools;
pub mod caches;
pub mod config;
mod config_error;
pub mod config_file;
pub mod daemon_handoff;
pub mod daemon_owner;
pub mod env;
pub mod executable_link;
pub mod execution;
pub mod fetched_copies;
pub mod file_copies;
pub mod fsutil;
mod happy;
pub mod hooks;
pub mod host_readings;
pub mod installed;
pub mod instructions;
pub mod item_targets;
pub mod item_text;
pub mod jobserver;
pub mod launches;
pub mod lua;
pub mod named_commands;
pub mod paths;
pub mod percent;
pub mod placeholders;
pub mod presets;
pub mod process;
pub mod profile;
pub mod proxy;
pub mod python;
mod redaction;
pub mod releases;
pub mod removal;
pub mod repository;
pub mod reviews;
pub mod run_results;
pub mod scoping;
pub mod secrets;
pub mod service;
pub mod shell;
pub mod shoal_dirs;
pub mod skills;
pub mod span;
pub mod start_plan;
pub mod subject;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod tmp_dirs;
pub mod tools;
pub mod transfer;
pub mod triggers;
pub mod update;
pub mod value;
pub mod workers;
pub mod workspace_context;
pub mod worktree_names;

use shoal_forge_types as forge;
pub use shoal_protocol::refusal;
use shoal_protocol::time;
use shoal_protocol::{agent, model, protocol, resources, sim, state, validate};
use shoal_subprocess as subprocess;

/// Tokio worker threads get more stack than its 2 MiB default: the daemon
/// polls deep async paths, such as manual cleanup's removal, whose debug
/// builds overflow that on Linux. Unused stack is reserved, not committed.
pub const WORKER_STACK: usize = 8 << 20;

#[cfg(test)]
mod helper_tests {
    crate::helper_tests!();
}
#[cfg(test)]
crate::prepare_test_process!();
