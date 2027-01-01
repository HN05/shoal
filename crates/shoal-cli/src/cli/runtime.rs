//! The Tokio runtime a `shoal` process runs on.
use std::time::Duration;

use tokio::runtime::Builder;

use crate::WORKER_STACK;

/// The worker threads of a command's runtime. A command mostly waits, and a
/// machine keeps dozens of them running, each thread with a stack and
/// allocator pages of its own. Two let a task go on while another computes.
const COMMAND_WORKERS: usize = 2;

/// How long an idle blocking thread of the daemon stays. At Tokio's ten
/// seconds, light traffic keeps every thread a burst started, each with
/// allocator pages of its own (docs/design/daemon.md#blocking-jobs).
const DAEMON_KEEP_ALIVE: Duration = Duration::from_millis(100);

#[derive(Clone, Copy)]
pub(super) enum Runs {
    Daemon,
    Command,
}

pub(super) fn builder(runs: Runs) -> Builder {
    let mut runtime = Builder::new_multi_thread();
    runtime.enable_all().thread_stack_size(WORKER_STACK);
    match runs {
        Runs::Daemon => runtime.thread_keep_alive(DAEMON_KEEP_ALIVE),
        Runs::Command => runtime.worker_threads(COMMAND_WORKERS),
    };
    runtime
}

#[cfg(test)]
mod tests;
