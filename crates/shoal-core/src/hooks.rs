use std::{collections::BTreeMap, ffi::OsString, path::Path, process::Stdio, time::Duration};

use anyhow::{Context, Result, ensure};
use rustix::process::{Signal, kill_process_group};
use tokio::process::Command;

pub use crate::config::hooks::{HookDirectory, HookKind};
use crate::{
    env::Environment,
    model::{RepositoryPart, Space},
    paths::Paths,
    protocol::timing,
};
use shoal_protocol::resources::ResourceLease;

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

impl Hook<'_> {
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

fn command<P: RepositoryPart>(
    hook: Hook<'_>,
    space: &Space<P>,
    executable: &Path,
    process: (&Paths, &Environment),
    configured_env: &BTreeMap<String, OsString>,
) -> Result<Command> {
    let mut command = payload::command(hook, space, executable, process, configured_env)?;
    command.process_group(0).kill_on_drop(true);
    Ok(command)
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
    let mut child = command(hook, workspace, executable, process, configured_env)?
        .stdin(Stdio::null())
        .spawn()
        .with_context(|| format!("launch {} {}", hook.kind().key(), executable.display()))?;
    let group = child.id().context("hook process ID unavailable")?;
    let status = tokio::select! {
        status = child.wait() => status,
        () = stop => {
            stop_group(&mut child, group).await?;
            anyhow::bail!("{} was stopped; the workspace is kept", hook.kind().key());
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
    let command = command(hook, space, executable, process, configured_env)?;
    crate::subprocess::Run::new(command)
        .timeout(DETACHED_TIMEOUT)
        .checked()
        .await
        .with_context(|| format!("run {} {}", hook.kind().key(), executable.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests;
