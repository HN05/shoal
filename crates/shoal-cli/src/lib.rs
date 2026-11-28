//! Shoal's CLI: the `shoal` command's arguments and commands.

// Every module sees the shared crate's print macros.
#[macro_use]
extern crate shoal_core;

mod cli;

#[cfg(test)]
use shoal_core::test_support;
use shoal_core::{
    agents, ai, build, config, config_file, daemon_handoff, daemon_owner, env, execution,
    fetched_copies, fsutil, git, installed, launches, named_commands, paths, process, profile,
    refusal, releases, removal, repository, reviews, scoping, service, sessions, shell, start_plan,
    stdout, subject, terminal, tools, transfer, update, workers, workspace_context,
};

use shoal_client as client;
use shoal_client::demos;
use shoal_core::WORKER_STACK;
use shoal_forge_types as forge;
use shoal_protocol::time;
use shoal_protocol::{agent, model, protocol, state, validate};
use shoal_workers::{following, opened_pull, operations, queued_starts};

pub use cli::entry::{RunDaemon, run};

#[cfg(test)]
mod helper_tests {
    shoal_core::helper_tests!();
}
#[cfg(test)]
shoal_core::prepare_test_process!();
