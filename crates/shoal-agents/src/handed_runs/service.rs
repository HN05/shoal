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

pub struct RunnerStart<'a> {
    pub run: &'a RunId,
    pub workspace: &'a SpaceId,
    pub handed: &'a HandedRun,
    pub output: &'a RunOutput,
    pub token: &'a ScopeToken,
    /// For a run a package brought here, when it first asked for admission on
    /// the machine it left, which its admission keeps.
    pub arrived_at: Option<UnixTime>,
}

pub struct Runner {
    pub process: Identity,
    pub exit: RunnerExit,
}

pub type RunnerExit = BoxFuture<'static, ()>;

pub struct Followers {
    following: Mutex<HashMap<RunId, usize>>,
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
    pub fn handed_run_space(&self, run: &RunId) -> Result<SpaceId> {
        let stored = get(&self.store.state(), run).with_context(|| format!("no run {run}"))?;
        Ok(stored.space_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn handed_run_followed(&self, run: &RunId) -> bool {
        self.handed_runs.followed(run)
    }

    /// `None`, which keeps the run attached, for a caller of no agent, since no
    /// stop of Shoal's ends its process, and for a run in another space than
    /// the agent's, whose result the agent of that space would receive.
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

    /// Fails while the end cannot be recorded, so its caller tries again.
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

    /// Returns `None` once `left`, which completes when the client goes,
    /// completes first. That cancels the run as [`cancelled_by_leaving`] says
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

    pub fn end_handed_runs(&self, id: &SpaceId) {
        for run in super::of_space(&self.store.state(), id) {
            if run.ended.is_none() {
                stop_runner(&run);
            }
        }
    }

    fn cancel_left_run(&self, run: &RunId) {
        let Some(stored) = get(&self.store.state(), run) else {
            return;
        };
        if cancelled_by_leaving(&stored) {
            stop_runner(&stored);
        }
    }

    /// `caller` must act in the run's space, as its runner does.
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

    /// Returns the runs it newly kept, which [`Self::release_runs`] takes when
    /// the stop is not delivered.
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

    /// A daemon that did not start them watches them until they exit.
    pub fn unended_runs(&self) -> Vec<(RunId, Option<Identity>)> {
        super::unended(&self.store.state())
    }

    /// Ends `run` in the same write, so no package carries it on whether or not its
    /// runner reports the end.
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

    pub fn handed_runners(&self) -> Vec<Identity> {
        (super::unended(&self.store.state()).into_iter())
            .filter_map(|(_, runner)| runner)
            .collect()
    }
}

fn written_result(run: &StoredRun) -> Option<RunResult> {
    let file = run.output.result();
    shoal_core::run_results::read(&file).unwrap_or_else(|error| {
        log!("the result of run {}: {error:#}", run.run_id);
        None
    })
}

fn stop_runner(run: &StoredRun) {
    if let Some(runner) = &run.runner
        && let Err(error) = signal(runner, Signal::TERM)
    {
        log!("stop the runner of run {}: {error:#}", run.run_id);
    }
}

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
