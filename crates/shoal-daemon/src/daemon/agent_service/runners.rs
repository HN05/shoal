//! The runners of the `shoal run` commands callers hand over, which run in
//! sessions of their own with their callers' environments.
use std::{ffi::OsString, future::Future, process::Stdio, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use shoal_agents::daemon::Runners;
use shoal_agents::handed_runs::{Runner, RunnerStart};
use shoal_core::backoff::Backoff;
use shoal_ids::run_ids::RunId;

use crate::daemon::Manager;
use crate::workers::{Worker, detached_command, internal_command};

impl Runners for Manager {
    fn start_runner(&self, start: RunnerStart<'_>) -> Result<Runner> {
        let stdout = output_file(&start.output.stdout)?;
        let stderr = output_file(&start.output.stderr)?;
        let mut command = match self.operations.fakes() {
            true => fake_runner(),
            false => runner_command(self, &start)?,
        };
        command
            .env_clear()
            .envs(&start.handed.env)
            .envs(shoal_core::env::git::system_config_variable())
            // The runner runs outside the caller's process tree and work
            // scope, so an agent's stop of its tree leaves the run alone.
            .env_remove(shoal_core::env::EXECUTION_ID)
            .env_remove(shoal_core::env::ADMITTED_RUN)
            .env_remove(shoal_core::env::WAITING_HOOK)
            .env(shoal_core::env::SCOPE_TOKEN, start.token.expose())
            .current_dir(&start.handed.working_directory)
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr);
        let mut child = command.spawn().context("start the runner")?;
        let process = (child.id())
            .map(shoal_core::process::identity::capture)
            .transpose()?
            .flatten()
            .context("the runner cannot be identified")?;
        let exit = Box::pin(async move {
            let _ = child.wait().await;
        });
        Ok(Runner { process, exit })
    }
}

/// How often a daemon checks whether a runner an earlier daemon started
/// still runs.
const EARLIER_RUNNER_CHECK: Duration = Duration::from_secs(5);

/// The waits between attempts to end a run whose runner exited, while the
/// end cannot be recorded.
const END_RETRY: Backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(60));

impl Manager {
    /// End `run` once `exit` completes as its runner exits, unless the
    /// runner reported the end, trying again until it is recorded.
    pub(crate) fn watch_runner(
        self: &Arc<Self>,
        run: RunId,
        exit: impl Future<Output = ()> + Send + 'static,
    ) {
        let manager = self.clone();
        tokio::spawn(async move {
            exit.await;
            let attempt = || manager.agents.runner_exited(&*manager, run.clone());
            let failed = |error: anyhow::Error| {
                crate::daemon::log!("end run {run}, whose runner exited: {error:#}");
            };
            END_RETRY.until_ok(attempt, failed).await;
        });
    }

    /// Start the runs packages brought here, now and after each change of
    /// the store, once their worktrees are ready, and watch their runners,
    /// until the manager goes.
    pub(crate) fn start_carried_runs(self: &Arc<Self>) {
        let (manager, mut changed) = (Arc::downgrade(self), self.store.watch_log());
        tokio::spawn(async move {
            loop {
                let Some(manager) = manager.upgrade() else {
                    return;
                };
                for (run, exit) in manager.agents.start_carried_runs(&*manager).await {
                    manager.watch_runner(run, exit);
                }
                drop(manager);
                if changed.changed().await.is_err() {
                    return;
                }
            }
        });
    }

    /// Watch the runners of the runs an earlier daemon started, which no
    /// process of this one waits on. A run whose runner is gone, or was
    /// never recorded, ends at once.
    pub(crate) fn watch_earlier_runners(self: &Arc<Self>) {
        for (run, runner) in self.agents.unended_runs() {
            self.watch_runner(run, async move {
                if let Some(runner) = runner {
                    shoal_core::process::identity::exited(&runner, EARLIER_RUNNER_CHECK).await;
                }
            });
        }
    }
}

fn output_file(path: &std::path::Path) -> Result<std::fs::File> {
    (std::fs::OpenOptions::new().create(true).append(true))
        .open(path)
        .with_context(|| format!("open {}", path.display()))
}

/// The runner of `start`, which runs this binary detached from the daemon.
fn runner_command(manager: &Manager, start: &RunnerStart<'_>) -> Result<tokio::process::Command> {
    let handed = start.handed;
    let key = serde_json::to_string(&handed.key)?;
    let configured = (handed.configured.as_ref())
        .map(serde_json::to_string)
        .transpose()?;
    let command: Vec<OsString> = handed.command.iter().map(Into::into).collect();
    let result = start.output.result();
    let worker = Worker::Runner {
        run: start.run,
        workspace: start.workspace,
        result: &result,
        key: &key,
        configured: configured.as_deref(),
        now: handed.now,
        directory: handed.directory.as_deref(),
        arrived_at: start.arrived_at,
        command: &command,
    };
    Ok(detached_command(&internal_command(
        &manager.paths,
        false,
        worker,
    )?))
}

/// A test daemon's runner, which runs nothing until a cancel or the test's
/// end stops it.
fn fake_runner() -> tokio::process::Command {
    let mut command = tokio::process::Command::new("/bin/sleep");
    command.arg("3600").kill_on_drop(true);
    command
}
