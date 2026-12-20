//! Starts queued agents and restores as slots free, and the waiting
//! preparations of new workspaces as what they wait for allows, and keeps
//! starting entries' slots while their launch runs.
use shoal_daemon_base::operations::Operations;
use std::{sync::Arc, time::Duration};

use anyhow::Result;

use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use crate::paths::Paths;
use crate::queue::Start;

/// Bounds how long a freed slot can wait when nothing wakes the dispatcher,
/// such as a stopped agent's forgotten record.
pub(crate) const SWEEP_INTERVAL: Duration = Duration::from_secs(15);
/// Lets a burst of state changes settle into one pass. A unit test, which
/// waits for each pass it starts, lets one settle only briefly.
const SETTLE: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_millis(500)
};

pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    if let Err(error) = agents.refresh_starting_entries().await {
        log!("agent queue: {error:#}");
    }
    let mut changed = agents.store.watch_changes();
    let mut config = agents.config.watch();
    // Restores wait for sustained healthy readings.
    let mut recovered = agents.overload_recovery.watch();
    loop {
        {
            let _operation = agents.gates.operation().await;
            agents
                .slow_record
                .pass("agent queue", dispatch(&agents, &daemon))
                .await;
        }
        tokio::select! {
            _ = changed.changed() => {}
            _ = config.changed() => {}
            _ = recovered.changed() => {}
            _ = agents.agent_queue.woken() => {}
            _ = tokio::time::sleep(SWEEP_INTERVAL) => {}
        }
        tokio::time::sleep(SETTLE).await;
        changed.borrow_and_update();
        config.borrow_and_update();
        recovered.borrow_and_update();
    }
}

/// Start the queued agents and preparations that may start now.
async fn dispatch(agents: &Agents, daemon: &Arc<dyn Daemon>) {
    if let Err(error) = agents.dispatch_queue(&**daemon).await {
        log!("agent queue: {error:#}");
    }
    // Under the caller's operation, so an update cannot quiesce between a
    // preparation's release and its operation's start.
    if let Err(error) = daemon
        .clone()
        .preparations()
        .start_waiting_preparations(shoal_store::watches::Changes::Rebuild)
        .await
    {
        log!("waiting preparations: {error:#}");
    }
}

/// Refuse a start the queue's worker would open in a background place
/// under `settings`, for a caller whose place `env` records, when no host
/// the daemon, which inherited `inherited`, reaches can take it there; a
/// test daemon's faked workers, as `operations` says, open none.
pub fn ensure_background_start(
    operations: &Operations,
    settings: &crate::config::Effective,
    env: &std::collections::BTreeMap<String, String>,
    inherited: &shoal_core::env::Environment,
) -> Result<()> {
    if operations.fakes() {
        return Ok(());
    }
    shoal_terminal::queued::ensure_queued_background(settings, env, inherited)
}

/// Run the queue start worker for `start`, detached from the daemon,
/// with the multiplexer variables of the terminal that queued it.
pub fn spawn_start(operations: &Operations, paths: &Paths, start: &Start) -> Result<()> {
    use crate::workers::{Worker, detached_command, internal_command};
    use anyhow::Context as _;
    use std::process::Stdio;

    // Only a test daemon fakes them, which a build without its support
    // never runs.
    if operations.fakes() {
        #[cfg(any(test, feature = "test-support"))]
        return fake::start(start);
    }

    let argv = internal_command(
        paths,
        false,
        Worker::QueueStart {
            entry: start.id.as_str(),
        },
    )?;
    let mut command = detached_command(&argv);
    shoal_terminal::apply_start_environment(command.as_std_mut(), &start.env);
    let mut child = command
        .current_dir(&paths.home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("start the queued agent")?;
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    Ok(())
}

mod hold;
pub use hold::hold;

#[cfg(any(test, feature = "test-support"))]
pub mod fake;
