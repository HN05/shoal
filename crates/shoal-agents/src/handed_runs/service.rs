use std::{
    collections::HashMap,
    future::Future,
    sync::{Mutex, PoisonError},
};

use anyhow::{Context as _, Result, ensure};
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_ids::{
    execution_ids::ExecutionId, report_ids::ReportId, run_ids::RunId, space_ids::SpaceId,
};
use shoal_protocol::{
    handed_runs::{HandedRun, RunEnd, RunOutput, RunResult, StartedRun},
    model::Repository,
    processes::Identity,
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
};
use tokio::sync::watch;

use super::{
    StoredRun, cancelled_by_leaving, discard, end, get, insert, keep_for_stop, record_runner,
    release, send_missed,
};
use crate::process::identity::{Signal, signal};
use crate::time::UnixTime;
use crate::{Agents, daemon::Daemon, log};

/// What a runner needs to start: its run, the workspace it runs in, what it
/// runs, the files its output goes to and the token it acts with.
pub struct RunnerStart<'a> {
    pub run: &'a RunId,
    pub workspace: &'a SpaceId,
    pub handed: &'a HandedRun,
    pub output: &'a RunOutput,
    pub token: &'a ScopeToken,
    /// For a run a package brought here, when it first asked for admission
    /// on the machine it left, which its admission keeps.
    pub arrived_at: Option<UnixTime>,
}

/// A runner that started: its process, and its exit.
pub struct Runner {
    pub process: Identity,
    pub exit: RunnerExit,
}

/// Completes once a runner exits.
pub type RunnerExit = BoxFuture<'static, ()>;

/// The clients that follow each run, which a daemon restart disconnects.
pub struct Followers {
    following: Mutex<HashMap<RunId, usize>>,
    /// Changes each time a run ends.
    ended: watch::Sender<()>,
}

impl Default for Followers {
    fn default() -> Self {
        Self {
            following: Mutex::default(),
            ended: watch::Sender::new(()),
        }
    }
}

impl Followers {
    fn follow(&self, run: &RunId) -> Following<'_> {
        let mut following = self
            .following
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *following.entry(run.clone()).or_default() += 1;
        Following {
            followers: self,
            run: run.clone(),
        }
    }

    fn followed(&self, run: &RunId) -> bool {
        let following = self
            .following
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        following.contains_key(run)
    }
}

/// A client following a run, until dropped.
struct Following<'a> {
    followers: &'a Followers,
    run: RunId,
}

impl Drop for Following<'_> {
    fn drop(&mut self) {
        let mut following =
            (self.followers.following.lock()).unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = following.get_mut(&self.run) {
            *count -= 1;
            if *count == 0 {
                following.remove(&self.run);
            }
        }
    }
}

impl Agents {
    /// The space the run `run` runs in.
    pub fn handed_run_space(&self, run: &RunId) -> Result<SpaceId> {
        let stored = get(&self.store.state(), run).with_context(|| format!("no run {run}"))?;
        Ok(stored.space_id)
    }

    /// Whether a client follows `run`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn handed_run_followed(&self, run: &RunId) -> bool {
        self.handed_runs.followed(run)
    }

    /// Hand `handed` in the workspace `space` names to a runner, which runs
    /// it apart from the process tree of `caller`, an agent's process. Return
    /// none, which keeps the run attached, for a caller of no agent, since
    /// no stop of Shoal's ends its process, and for a run in another space
    /// than the agent's, whose result the agent of that space would receive.
    /// Otherwise return the run with the files its output goes to, and the
    /// runner's exit, after which [`Self::runner_exited`] ends the run.
    pub async fn hand_run(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        (space, handed): (&SpaceSelector, HandedRun),
    ) -> Result<Option<(StartedRun, RunnerExit)>> {
        let Some(agent) = self.caller_agent(caller).await else {
            return Ok(None);
        };
        let space = daemon.spaces().space(space).await?;
        let workspace = (space.into_workspace())
            .map_err(|chat| anyhow::anyhow!("{} has no worktree to run a command in", chat.name))?;
        if workspace.id != agent.space_id {
            return Ok(None);
        }
        let repository = daemon
            .repositories()
            .repository(workspace.repository_id())
            .await?;
        let run = RunId::generate();
        let output = output_files(&repository, &workspace.id, &run)?;
        let token = self
            .record_handed_run(&run, &workspace.id, &handed, &output)
            .await?;
        let start = RunnerStart {
            run: &run,
            workspace: &workspace.id,
            handed: &handed,
            output: &output,
            token: &token,
            arrived_at: None,
        };
        let runner = match daemon.runners().start_runner(start) {
            Ok(runner) => runner,
            Err(error) => {
                let (id, records) = (run.clone(), self.records.clone());
                (self.store)
                    .write(move |tx| discard(tx, &*records, &id))
                    .await?;
                return Err(error.context("start the command's runner"));
            }
        };
        let (id, process) = (run.clone(), runner.process);
        (self.store)
            .write(move |tx| {
                record_runner(tx, &id, process);
                Ok(())
            })
            .await?;
        Ok(Some((StartedRun { run, output }, runner.exit)))
    }

    /// End `run`, whose runner exited without reporting its end, with the
    /// result the runner wrote, or as lost where it wrote none. Fails while
    /// the end cannot be recorded, as when the store or the space's alerts
    /// refuse it, which a retry records once they take it.
    pub async fn runner_exited(&self, daemon: &dyn Daemon, run: RunId) -> Result<()> {
        let Some(stored) = get(&self.store.state(), &run) else {
            return Ok(());
        };
        if stored.ended.is_some() {
            return Ok(());
        }
        let written = written_result(&stored);
        if written.is_none() {
            log!("the runner of run {run} exited without recording its result");
        }
        self.record_run_end(daemon, run, written).await
    }

    /// Record `run` of `handed` in the workspace `workspace`, with a token
    /// its runner acts with, which it returns, and remove the output files
    /// of the runs that expired.
    async fn record_handed_run(
        &self,
        run: &RunId,
        workspace: &SpaceId,
        handed: &HandedRun,
        output: &RunOutput,
    ) -> Result<ScopeToken> {
        let (run, space_id) = (run.clone(), workspace.clone());
        let (command, output) = (handed.key.to_string(), output.clone());
        let handed = handed.clone();
        let records = self.records.clone();
        let now = UnixTime::now();
        let (token, expired) = (self.store)
            .write(move |tx| {
                let token = records.scope().issue(tx, &space_id)?;
                let stored = StoredRun {
                    run_id: run,
                    space_id,
                    command,
                    output,
                    token: token.clone(),
                    runner: None,
                    started_at: now,
                    kept: false,
                    ended: None,
                    handed: Some(handed),
                    carried_in: None,
                    carried: false,
                };
                Ok((token, insert(tx, stored, now)))
            })
            .await?;
        remove_outputs(expired).await;
        Ok(token)
    }

    /// Follow `run` until it ends, unless `left`, which completes once the
    /// client goes, completes first. Returns its result, or none once the
    /// client left, which cancels the run as [`cancelled_by_leaving`] says
    /// when no other client follows it.
    pub async fn follow_run(
        &self,
        run: &RunId,
        left: impl Future<Output = ()>,
    ) -> Result<Option<RunEnd>> {
        let following = self.handed_runs.follow(run);
        let mut ended = self.handed_runs.ended.subscribe();
        let mut left = std::pin::pin!(left);
        loop {
            let stored = get(&self.store.state(), run).with_context(|| format!("no run {run}"))?;
            if let Some(ended) = stored.ended {
                return Ok(Some(ended.end(&stored)));
            }
            tokio::select! {
                _ = ended.changed() => {}
                () = &mut left => break,
            }
        }
        drop(following);
        if !self.handed_runs.followed(run) {
            self.cancel_left_run(run);
        }
        Ok(None)
    }

    /// End the runs that runners hold for the space `id`, as `shoal done`
    /// does.
    pub fn end_handed_runs(&self, id: &SpaceId) {
        for run in super::of_space(&self.store.state(), id) {
            if run.ended.is_none() {
                stop_runner(&run);
            }
        }
    }

    /// Stop the runner of `run`, which its last client left, unless
    /// [`cancelled_by_leaving`] says otherwise.
    fn cancel_left_run(&self, run: &RunId) {
        let Some(stored) = get(&self.store.state(), run) else {
            return;
        };
        if cancelled_by_leaving(&stored) {
            stop_runner(&stored);
        }
    }

    /// Record that `run` ended with `result`, as its runner reports, and
    /// deliver the result. `caller` must act in the run's space, as its
    /// runner does.
    pub async fn end_run(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        run: RunId,
        result: RunResult,
    ) -> Result<()> {
        let stored = get(&self.store.state(), &run).with_context(|| format!("no run {run}"))?;
        ensure!(
            caller.space_id == stored.space_id,
            "run {run} belongs to space {}; only a process of that space reports its end",
            stored.space_id
        );
        self.record_run_end(daemon, run, Some(result)).await
    }

    /// Record that `run` ended with `result`, none for a lost run, and
    /// deliver the result.
    pub(super) async fn record_run_end(
        &self,
        daemon: &dyn Daemon,
        run: RunId,
        result: Option<RunResult>,
    ) -> Result<()> {
        let followed = self.handed_runs.followed(&run);
        let records = self.records.clone();
        let now = UnixTime::now();
        let follow_ups = (self.store)
            .write(move |tx| end(tx, &*records, &run, result, (followed, now)))
            .await?;
        self.handed_runs.ended.send_replace(());
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// Keep the running runs of the space whose agent `execution` runs from
    /// the end of the clients that agent ran, as Shoal stops it now. Returns
    /// the runs it newly kept, which [`Self::release_runs`] takes when the
    /// stop is not delivered.
    pub(crate) async fn keep_runs_for_stop(&self, execution: &ExecutionId) -> Vec<RunId> {
        let execution = execution.clone();
        let kept = (self.store)
            .write(move |tx| {
                let state = tx.state();
                let space = shoal_store::executions::get(&state, &execution)
                    .map(|execution| execution.space_id.clone());
                Ok(space.map_or_else(Vec::new, |space| keep_for_stop(tx, &space)))
            })
            .await;
        kept.unwrap_or_else(|error| {
            log!("keep the runs of a stopped agent: {error:#}");
            Vec::new()
        })
    }

    /// Let the end of their clients cancel `runs` again, which
    /// [`Self::keep_runs_for_stop`] kept for a stop that was not delivered.
    pub(crate) async fn release_runs(&self, runs: Vec<RunId>) {
        if runs.is_empty() {
            return;
        }
        let released = (self.store)
            .write(move |tx| {
                release(tx, &runs);
                Ok(())
            })
            .await;
        if let Err(error) = released {
            log!("release the runs of an agent whose stop failed: {error:#}");
        }
    }

    /// Send the agent `execution` runs, which Shoal stopped, the results it
    /// missed.
    pub(crate) async fn send_missed_results(&self, daemon: &dyn Daemon, execution: &ExecutionId) {
        let (execution, records) = (execution.clone(), self.records.clone());
        let sent = (self.store)
            .write(move |tx| {
                let state = tx.state();
                match shoal_store::executions::get(&state, &execution) {
                    Some(execution) => send_missed(tx, &*records, &execution.space_id),
                    None => Ok(Default::default()),
                }
            })
            .await;
        match sent {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!("send a stopped agent the results it missed: {error:#}"),
        }
    }

    /// The runs that have not ended, with their runners where recorded,
    /// which a daemon that did not start them watches until they exit,
    /// then ends with [`Self::runner_exited`].
    pub fn unended_runs(&self) -> Vec<(RunId, Option<Identity>)> {
        super::unended(&self.store.state())
    }

    /// Keep `argv`, a command that a stop ended as it waited in `space`, for
    /// `shoal resume`, as `report` reports it, and end `run`, the handed run
    /// whose runner runs it, in the same write, so no package carries the
    /// run on whether or not its runner reports the end.
    pub async fn keep_ended_command(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        (argv, report): (Vec<String>, ReportId),
        run: Option<RunId>,
    ) -> Result<()> {
        let followed = run
            .as_ref()
            .is_some_and(|run| self.handed_runs.followed(run));
        let records = self.records.clone();
        let space = space.clone();
        // A command that never ran has no execution, so its record takes an
        // ID of its own.
        let execution = ExecutionId::generate();
        let now = UnixTime::now();
        let follow_ups = (self.store)
            .write(move |tx| {
                let key = (&space, &execution);
                let saved =
                    crate::saved_agents::saving::save_command(tx, key, (argv, report), now)?;
                let Some(run) = &run else {
                    return Ok(saved);
                };
                let ended = super::end_kept(tx, &*records, (&space, run), (followed, now))?;
                Ok(saved.and(ended))
            })
            .await?;
        self.handed_runs.ended.send_replace(());
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// The processes of the runners whose runs have not ended, which Shoal
    /// tracks through the runs' records, whichever daemon started them.
    pub fn handed_runners(&self) -> Vec<Identity> {
        (super::unended(&self.store.state()).into_iter())
            .filter_map(|(_, runner)| runner)
            .collect()
    }
}

/// The result the runner of `run` wrote, none where it wrote none or the
/// file cannot be read.
fn written_result(run: &StoredRun) -> Option<RunResult> {
    let file = run.output.result();
    shoal_core::run_results::read(&file).unwrap_or_else(|error| {
        log!("the result of run {}: {error:#}", run.run_id);
        None
    })
}

/// Stop the runner of `run`, which stops its command as an interrupt would.
fn stop_runner(run: &StoredRun) {
    if let Some(runner) = &run.runner
        && let Err(error) = signal(runner, Signal::TERM)
    {
        log!("stop the runner of run {}: {error:#}", run.run_id);
    }
}

/// The files the output of `run` in `workspace` goes to, in the
/// workspace's temporary directory, which goes with the workspace.
pub(super) fn output_files(
    repository: &Repository,
    workspace: &SpaceId,
    run: &RunId,
) -> Result<RunOutput> {
    let runs = crate::tmp_dirs::directory(repository, workspace)?.join("shoal-runs");
    std::fs::create_dir_all(&runs).with_context(|| format!("create {}", runs.display()))?;
    Ok(RunOutput {
        stdout: runs.join(format!("{run}.out")),
        stderr: runs.join(format!("{run}.err")),
    })
}

/// Remove the output files of runs that expired, of which a lost run's
/// result is missing.
pub(super) async fn remove_outputs(expired: Vec<std::path::PathBuf>) {
    for output in expired {
        match tokio::fs::remove_file(&output).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                log!("output of an expired run at {}: {error}", output.display());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
