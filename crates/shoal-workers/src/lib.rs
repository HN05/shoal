//! The execution wrapper and the workers: the code that runs in the
//! processes Shoal starts and calls the daemon.

pub mod agent_hooks;
pub mod arrivals;
pub mod attach;
pub mod caller;
pub mod copy_ignored;
pub mod demo_starts;
pub mod execution;
pub mod following;
pub mod git_credential;
pub mod handed_runs;
pub mod history;
pub mod homes;
pub mod hosting;
pub mod launch;
pub mod moves;
pub mod opened_pull;
pub mod operations;
pub mod places;
pub mod preparation;
mod proxy;
pub mod push_gate;
pub mod queued_launches;
pub mod queued_starts;
mod readiness;
pub mod reopening;
pub mod report;
pub mod resume;
pub mod resume_here;
pub mod secrets;
pub mod settings;
pub mod starts;
pub mod user_commands;
pub mod watchers;
pub mod wrapper_requests;

#[cfg(test)]
mod test_daemon;

use shoal_client as client;
use shoal_core::{
    agents, ai, caches, config, env, fsutil, hooks, installed, paths, process, releases,
    repository, scoping, shell, subject, tools, workers, workspace_context,
};
use shoal_forge_types as forge;
use shoal_git as git;
use shoal_protocol::{agent, model, protocol, state, time};
use shoal_terminal as terminal;
use shoal_terminal::sessions;

#[cfg(test)]
use shoal_core::test_support;

#[cfg(test)]
mod helper_tests {
    shoal_core::helper_tests!();
}
#[cfg(test)]
shoal_core::prepare_test_process!();
