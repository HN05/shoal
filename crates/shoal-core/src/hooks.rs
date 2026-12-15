use std::{collections::BTreeMap, ffi::OsString, path::Path, process::Stdio, time::Duration};

use anyhow::{Context, Result, ensure};
use rustix::process::{Signal, kill_process_group};
use shoal_ids::space_ids::SpaceId;
use tokio::process::Command;

pub use crate::config::hooks::{HookDirectory, HookKind};
use crate::{
    env::Environment,
    model::{RepositoryPart, Space},
    paths::Paths,
    process::tier,
    protocol::timing,
    service::work::launch,
};
use shoal_protocol::{executions::Tier, resources::ResourceLease};

mod payload;

const DETACHED_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy)]
pub enum Hook<'a> {
    PreSetup,
    PostSetup,
    PreRemove,
    PostRemove(&'a Path),
    PostDone(&'a crate::model::Completion),
    PostReady(&'a [crate::model::ReviewMark]),
    PostAgentExit {
        agent: &'a crate::agent::Agent,
        exit_code: Option<i32>,
        complete: bool,
    },
    PostResourceAcquire(&'a ResourceLease),
    PreResourceRelease(&'a ResourceLease),
}

impl<'a> Hook<'a> {
    fn directory(self, workdir: &'a Path) -> &'a Path {
        let checkout = match self {
            Hook::PostRemove(checkout) => checkout,
            _ => workdir,
        };
        self.kind().directory().path(workdir, checkout)
    }

    pub(crate) fn kind(self) -> HookKind {
        match self {
            Hook::PreSetup => HookKind::PreSetup,
            Hook::PostSetup => HookKind::PostSetup,
            Hook::PreRemove => HookKind::PreRemove,
            Hook::PostRemove(_) => HookKind::PostRemove,
            Hook::PostDone(_) => HookKind::PostDone,
            Hook::PostReady(_) => HookKind::PostReady,
            Hook::PostAgentExit { .. } => HookKind::PostAgentExit,
            Hook::PostResourceAcquire(_) => HookKind::PostResourceAcquire,
            Hook::PreResourceRelease(_) => HookKind::PreResourceRelease,
        }
    }
}

async fn command<P: RepositoryPart>(
    hook: Hook<'_>,
    space: &Space<P>,
    executable: &Path,
    (paths, env): (&Paths, &Environment),
    configured_env: &BTreeMap<String, OsString>,
) -> Result<Command> {
    let mut command = payload::command(hook, space, executable, (paths, env), configured_env)?;
    if cfg!(target_os = "linux") {
        let launcher = launch::launcher(Tier::Work, env).await;
        command = work_command(command, &space.id, launcher);
    }
    command.process_group(0).kill_on_drop(true);
    Ok(command)
}

fn work_command(payload: Command, space: &SpaceId, launcher: &[OsString]) -> Command {
    let mut command = launch::launched(payload, launcher, Some(space));
    tier::start_at(&mut command, Tier::Work);
    command
}

/// The machine's own work runs no hooks: a PR's worktree config could name
/// them, and they would run as the user.
fn runs_hooks<R: RepositoryPart>(space: &Space<R>) -> bool {
    !space.is_machine_work()
}

pub async fn run_until(
    hook: Hook<'_>,
    workspace: &crate::model::Workspace,
    executable: &Path,
    process: (&Paths, &Environment),
    configured_env: &BTreeMap<String, OsString>,
    stop: impl Future<Output = ()>,
) -> Result<()> {
    if !runs_hooks(workspace) {
        return Ok(());
    }
    let stopped = || anyhow::anyhow!("{} was stopped; the workspace is kept", hook.kind().key());
    tokio::pin!(stop);
    let mut command = tokio::select! {
        biased;
        () = &mut stop => return Err(stopped()),
        command = command(hook, workspace, executable, process, configured_env) => command?,
    };
    let mut child = command
        .stdin(Stdio::null())
        .spawn()
        .with_context(|| format!("launch {} {}", hook.kind().key(), executable.display()))?;
    let group = child.id().context("hook process ID unavailable")?;
    let status = tokio::select! {
        status = child.wait() => status,
        () = stop => {
            stop_group(&mut child, group).await?;
            return Err(stopped());
        }
    }
    .with_context(|| format!("wait for {} {}", hook.kind().key(), executable.display()))?;
    ensure!(
        status.success(),
        "{} exited with {}; the workspace is kept",
        hook.kind().key(),
        crate::execution::exit_code(status)
    );
    Ok(())
}

async fn stop_group(child: &mut tokio::process::Child, group: u32) -> Result<()> {
    let leader = crate::process::pid(group).context("hook process ID out of range")?;
    // A group none of whose members is left has nothing to stop.
    let _ = kill_process_group(leader, Signal::TERM);
    let exited = async {
        child.wait().await?;
        crate::process::identity::group_exited(group).await
    };
    if !matches!(
        tokio::time::timeout(timing::EXECUTION_STOP_GRACE, exited).await,
        Ok(Ok(()))
    ) {
        let _ = kill_process_group(leader, Signal::KILL);
        child.wait().await?;
    }
    Ok(())
}

pub async fn run_detached<P: RepositoryPart>(
    hook: Hook<'_>,
    space: &Space<P>,
    executable: &Path,
    process: (&Paths, &Environment),
    configured_env: &BTreeMap<String, OsString>,
) -> Result<()> {
    if !runs_hooks(space) {
        return Ok(());
    }
    let run = async {
        let command = command(hook, space, executable, process, configured_env).await?;
        crate::subprocess::Run::new(command).checked().await
    };
    tokio::time::timeout(DETACHED_TIMEOUT, run)
        .await
        .map_err(|_| detached_timeout(hook, executable, space.workdir.path()))?
        .with_context(|| format!("run {} {}", hook.kind().key(), executable.display()))?;
    Ok(())
}

fn detached_timeout(hook: Hook<'_>, executable: &Path, workdir: &Path) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        format!(
            "{} {} in {} did not finish within {} seconds and was stopped",
            hook.kind().key(),
            executable.display(),
            hook.directory(workdir).display(),
            DETACHED_TIMEOUT.as_secs()
        ),
    )
}

#[cfg(test)]
mod tests;
