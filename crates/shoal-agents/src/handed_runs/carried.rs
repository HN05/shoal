//! The runs a package of their space carries to another machine, and those
//! a package brought here, which start once the space's worktree is ready.
//! `docs/design/hub.md#hand-over` says when a package carries them.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::AlertKind;
use shoal_ids::{run_ids::RunId, space_ids::SpaceId};
use shoal_protocol::handed_runs::{HandedRun, KeptRun, RunOutput, RunResult};
use shoal_store::{State, Write};

use super::{
    Delivery, RunKind, RunWriter, StoredRun, get, insert, of_space, record_runner,
    service::RunnerStart, update,
};
use crate::model::Space;
use crate::state::WorkspaceState;
use crate::time::UnixTime;
use crate::{Agents, daemon::Daemon, daemon::Records, follow_ups::FollowUps, log, messages};

/// The variables every process of a machine gets, and those its space adds,
/// which a carried run takes from the machine it runs on.
pub struct Shared {
    pub machine: BTreeMap<String, String>,
    pub space: BTreeMap<String, String>,
}

/// Variables that name what only the machine a run started on has, such as
/// its tools, its directories and its login session.
const MACHINE_VARIABLES: &[&str] = &[
    "PATH",
    "PWD",
    "OLDPWD",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "SSH_AUTH_SOCK",
    "SSH_AGENT_PID",
    "SSH_CONNECTION",
    "SSH_CLIENT",
    "SSH_TTY",
    "DISPLAY",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// Whether `run` came in a package and waits for its runner.
pub(super) fn waits_to_start(run: &StoredRun) -> bool {
    run.carried_in.is_some() && run.handed.is_none() && run.ended.is_none()
}

/// The runs that wait for their runners, by space.
fn waiting_by_space(state: &State) -> BTreeMap<SpaceId, Vec<StoredRun>> {
    let mut waiting = BTreeMap::<SpaceId, Vec<StoredRun>>::new();
    for run in (state.all::<RunKind>()).filter(|run| waits_to_start(run)) {
        waiting
            .entry(run.space_id.clone())
            .or_default()
            .push(run.clone());
    }
    waiting
}

/// Whether the runs a package brought to `space` start now: once its
/// worktree is ready. A space still preparing, or whose preparation failed
/// until `shoal setup` retries it, keeps them waiting.
fn starts_now(space: &Space) -> bool {
    (space.worktree()).is_some_and(|worktree| worktree.state == WorkspaceState::Ready)
}

/// Whether a package of its space carries `run` on: it waits or runs, or
/// ended as the hand-over that carries it stopped it.
fn carried_on(run: &StoredRun) -> bool {
    run.ended
        .is_none_or(|ended| ended.delivery == Delivery::Carried)
}

/// What a package carries of `run`, which ran in `worktree` with the
/// variables `shared` gives every process there beside the caller's own.
/// None for a run that ended, or one recorded without its command.
fn kept_run(run: &StoredRun, worktree: &Path, shared: &Shared) -> Option<KeptRun> {
    if !carried_on(run) {
        return None;
    }
    if let (Some(kept), None) = (&run.carried_in, &run.handed) {
        return Some(kept.clone());
    }
    let handed = run.handed.as_ref()?;
    let arrived_at = (run.carried_in.as_ref()).map_or(run.started_at, |kept| kept.arrived_at);
    let working_directory = (handed.working_directory.strip_prefix(worktree))
        .map(Path::to_path_buf)
        .unwrap_or_default();
    Some(KeptRun {
        command: handed.command.clone(),
        key: handed.key.clone(),
        configured: handed.configured.clone(),
        now: handed.now,
        directory: handed.directory.clone(),
        working_directory,
        env: own_variables(&handed.env, worktree, shared),
        arrived_at,
    })
}

/// The variables of `env` the caller set itself that another machine can
/// use: those neither its space sets nor its machine gives every process
/// alike, without those naming the machine's own paths and session or a
/// path in `worktree`, which the other machine lacks.
fn own_variables(
    env: &BTreeMap<String, String>,
    worktree: &Path,
    shared: &Shared,
) -> BTreeMap<String, String> {
    let worktree = worktree.to_string_lossy();
    (env.iter())
        .filter(|(name, value)| {
            !shared.space.contains_key(*name)
                && shared.machine.get(*name) != Some(value)
                && !MACHINE_VARIABLES.contains(&name.as_str())
                && !value.contains(worktree.as_ref())
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// What the runner of `kept` runs in `worktree`: the caller's own variables
/// over what this machine gives every process, under what the space sets
/// here.
fn handed_here(kept: &KeptRun, worktree: &Path, shared: &Shared) -> HandedRun {
    let mut env = shared.machine.clone();
    env.extend(kept.env.clone());
    env.extend(shared.space.clone());
    HandedRun {
        command: kept.command.clone(),
        key: kept.key.clone(),
        configured: kept.configured.clone(),
        now: kept.now,
        directory: kept.directory.clone(),
        working_directory: worktree.join(&kept.working_directory),
        env,
    }
}

/// `run`, which a hand-over carries on, unless it ended.
pub(crate) fn carried(run: &StoredRun) -> Option<StoredRun> {
    (run.ended.is_none() && !run.carried).then(|| StoredRun {
        carried: true,
        ..run.clone()
    })
}

/// `run` again its space's here, with its result as an update where the
/// hand-over that carried it ended it, since its space stayed. None for a
/// run no hand-over carried.
pub(crate) fn uncarried(run: &StoredRun) -> Option<StoredRun> {
    if !run.carried {
        return None;
    }
    let ended = (run.ended).map(|ended| match ended.delivery {
        Delivery::Carried => super::Ended {
            delivery: Delivery::Update,
            ..ended
        },
        Delivery::Follower | Delivery::Update => ended,
    });
    Some(StoredRun {
        carried: false,
        ended,
        ..run.clone()
    })
}

/// Mark the runs of the space `id` that have not ended as carried on by its
/// hand-over.
fn carry(tx: &Write<'_>, id: &SpaceId) {
    for run in of_space(&tx.state(), id).iter().filter_map(carried) {
        tx.put(&RunWriter::new(), run);
    }
}

/// Give the space `id`, which stayed here, back the runs its hand-over
/// carried, sending as updates the results of those it ended.
fn uncarry(tx: &Write<'_>, records: &dyn Records, id: &SpaceId) -> Result<FollowUps> {
    let mut follow_ups = FollowUps::default();
    for run in of_space(&tx.state(), id) {
        let Some(back) = uncarried(&run) else {
            continue;
        };
        let sent = (run.ended).filter(|ended| ended.delivery == Delivery::Carried);
        tx.put(&RunWriter::new(), back);
        if let Some(ended) = sent {
            let (message, kind) = (update(&run, ended.result), AlertKind::CommandEnded);
            let queued = messages::queue_shoal_message(tx, records, id, kind, &message)?;
            follow_ups = follow_ups.and(queued);
        }
    }
    Ok(follow_ups)
}

/// Record `kept`, a run a package of the space `id` brought here, as `run`
/// with `output`, to start once the space's worktree is ready.
fn keep(
    tx: &Write<'_>,
    records: &dyn Records,
    (id, run, output): (&SpaceId, RunId, RunOutput),
    kept: KeptRun,
    now: UnixTime,
) -> Result<Vec<PathBuf>> {
    let token = records.scope().issue(tx, id)?;
    let stored = StoredRun {
        run_id: run,
        space_id: id.clone(),
        command: kept.key.to_string(),
        output,
        token,
        runner: None,
        started_at: now,
        // No client follows it, so its result goes as an update.
        kept: true,
        ended: None,
        handed: None,
        carried_in: Some(kept),
        carried: false,
    };
    Ok(insert(tx, stored, now))
}

/// Record that the runner of the carried run `id` started with `handed`.
fn started(tx: &Write<'_>, id: &RunId, handed: HandedRun) {
    if let Some(run) = get(&tx.state(), id) {
        let handed = Some(handed);
        tx.put(&RunWriter::new(), StoredRun { handed, ..run });
    }
}

impl Agents {
    /// Mark the runs of `spaces`, which a hand-over sends to other
    /// machines, as carried on, before its stop ends them here.
    pub async fn carry_runs(&self, spaces: Vec<SpaceId>) {
        let carried = (self.store).write(move |tx| {
            spaces.iter().for_each(|id| carry(tx, id));
            Ok(())
        });
        if let Err(error) = carried.await {
            log!("mark the runs a hand-over carries: {error:#}");
        }
    }

    /// Give the space `id`, which a hand-over left here, back the runs the
    /// hand-over carried.
    pub async fn uncarry_runs(&self, daemon: &dyn Daemon, id: &SpaceId) {
        let (id, records) = (id.clone(), self.records.clone());
        let back = (self.store).write(move |tx| uncarry(tx, &*records, &id));
        match back.await {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!("give a space that stayed its runs back: {error:#}"),
        }
    }

    /// Give back the runs a hand-over the earlier daemon did not finish
    /// carried. A run lasts only as long as its space here, so each space
    /// they belong to stayed.
    pub async fn uncarry_earlier_runs(&self, daemon: &dyn Daemon) {
        let spaces: std::collections::BTreeSet<SpaceId> = (self.store.state().all::<RunKind>())
            .filter(|run| run.carried)
            .map(|run| run.space_id.clone())
            .collect();
        for id in &spaces {
            self.uncarry_runs(daemon, id).await;
        }
    }

    /// The runs a package of the workspace `id` carries.
    pub async fn kept_runs(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Vec<KeptRun>> {
        let runs = of_space(&self.store.state(), id);
        if runs.iter().all(|run| !carried_on(run)) {
            return Ok(Vec::new());
        }
        let worktree = daemon.spaces().space_by_id(id).await?;
        let worktree = (worktree.worktree())
            .map(|worktree| worktree.path.clone())
            .context("a space without a worktree runs no commands")?;
        let shared = self.shared_variables(daemon, id).await?;
        Ok((runs.iter())
            .filter_map(|run| kept_run(run, &worktree, &shared))
            .collect())
    }

    /// Keep `runs`, which a package of the workspace `id` brought here, to
    /// start once its worktree is ready.
    pub async fn keep_carried_runs(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        runs: Vec<KeptRun>,
    ) -> Result<()> {
        if runs.is_empty() {
            return Ok(());
        }
        let workspace = daemon.spaces().space_by_id(id).await?;
        let repository = daemon
            .repositories()
            .repository(
                workspace
                    .repository_id()
                    .context("a chat runs no commands")?,
            )
            .await?;
        let mut kept = Vec::new();
        for run in runs {
            let id = RunId::generate();
            let output = super::service::output_files(&repository, &workspace.id, &id)?;
            kept.push((id, output, run));
        }
        let (id, records, now) = (id.clone(), self.records.clone(), UnixTime::now());
        let expired = (self.store)
            .write(move |tx| {
                let mut expired = Vec::new();
                for (run, output, kept) in kept {
                    expired.extend(keep(tx, &*records, (&id, run, output), kept, now)?);
                }
                Ok(expired)
            })
            .await?;
        super::service::remove_outputs(expired).await;
        Ok(())
    }

    /// Start the runners of the runs packages brought here whose
    /// workspaces are prepared, each keeping its first arrival. Returns
    /// each runner's exit code once it exits, which [`Self::runner_exited`]
    /// takes. A run whose runner does not start ends as failed.
    pub async fn start_carried_runs(
        &self,
        daemon: &dyn Daemon,
    ) -> Vec<(RunId, BoxFuture<'static, i32>)> {
        let mut exits = Vec::new();
        for (id, waiting) in waiting_by_space(&self.store.state()) {
            match daemon.spaces().find_space(&id).await {
                Ok(Some(space)) if starts_now(&space) => {
                    exits.extend(self.start_runners(daemon, &space, waiting).await);
                }
                Ok(_) => {}
                Err(error) => log!("find the space of the runs a package brought: {error:#}"),
            }
        }
        exits
    }

    async fn start_runners(
        &self,
        daemon: &dyn Daemon,
        workspace: &Space,
        waiting: Vec<StoredRun>,
    ) -> Vec<(RunId, BoxFuture<'static, i32>)> {
        let id = &workspace.id;
        let shared = match self.shared_variables(daemon, id).await {
            Ok(shared) => shared,
            Err(error) => {
                log!("start the runs a package of {id} brought: {error:#}");
                for run in waiting {
                    self.fail_to_start(daemon, run.run_id).await;
                }
                return Vec::new();
            }
        };
        let Some(worktree) = workspace.worktree().map(|worktree| &worktree.path) else {
            return Vec::new();
        };
        let mut exits = Vec::new();
        for run in waiting {
            let Some(kept) = &run.carried_in else {
                continue;
            };
            match self
                .start_runner(daemon, &run, handed_here(kept, worktree, &shared))
                .await
            {
                Ok(exit) => exits.push((run.run_id, exit)),
                Err(error) => {
                    log!("start the runner of carried run {}: {error:#}", run.run_id);
                    self.fail_to_start(daemon, run.run_id).await;
                }
            }
        }
        exits
    }

    /// End the carried run `run`, whose runner did not start, as failed,
    /// sending its result to the agent as an update.
    async fn fail_to_start(&self, daemon: &dyn Daemon, run: RunId) {
        let failed = RunResult {
            code: 1,
            seconds: 0,
        };
        if let Err(error) = self.record_run_end(daemon, run, failed).await {
            log!("end a carried run whose runner did not start: {error:#}");
        }
    }

    /// Start the runner of `run`, a carried run, with `handed`, and record
    /// it.
    async fn start_runner(
        &self,
        daemon: &dyn Daemon,
        run: &StoredRun,
        handed: HandedRun,
    ) -> Result<BoxFuture<'static, i32>> {
        let start = RunnerStart {
            run: &run.run_id,
            workspace: &run.space_id,
            handed: &handed,
            output: &run.output,
            token: &run.token,
            arrived_at: run.carried_in.as_ref().map(|kept| kept.arrived_at),
        };
        let runner = daemon.runners().start_runner(start)?;
        let (run_id, process) = (run.run_id.clone(), runner.process);
        (self.store)
            .write(move |tx| {
                record_runner(tx, &run_id, process);
                started(tx, &run_id, handed);
                Ok(())
            })
            .await?;
        Ok(runner.exit)
    }

    /// What this machine gives every process, and what the space `id`
    /// adds.
    async fn shared_variables(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Shared> {
        Ok(Shared {
            machine: shoal_core::env::without_secrets(self.config.inherited()),
            space: daemon.spaces().space_environment(id).await?,
        })
    }
}

#[cfg(test)]
mod tests;
