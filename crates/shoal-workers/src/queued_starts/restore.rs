use shoal_protocol::reach::Question;
use std::ffi::OsString;

use anyhow::{Context as _, Result};

use super::ran::Ran;
use crate::{
    caller::Caller,
    client::{connection::CommandPaths, queue::Hold},
    model::{QueueEntry, Space},
    places::queued,
    protocol::ConfigTarget,
    sessions::Origin,
    terminal::queued::rerun_where_stopped,
};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceSelector;

/// A place that never runs the restore fails it.
pub(super) async fn start(caller: Caller<'_>, entry: &QueueEntry) -> Result<()> {
    let paths = caller.paths;
    let (Some(space), Some(execution)) = (&entry.space_id, &entry.execution) else {
        anyhow::bail!("the queued restore names no stopped agent");
    };
    let selector = SpaceSelector::id(space);
    let space = crate::client::spaces::present_space(paths, &selector, Question::Control)
        .await?
        .with_context(|| format!("no space {selector}"))?;
    let settings = crate::settings::of(paths, ConfigTarget::Space(selector.clone())).await?;
    let saved = crate::client::saved::read(paths, selector).await?;
    let stopped = saved.session(execution);
    let ran = Ran::create()?;
    let args = restore_args(&space, execution, entry, &ran);
    let agent = stopped.and_then(|stopped| stopped.agent.as_ref());
    if agent.is_some_and(|agent| crate::launch::runs_its_own_way(agent, &settings)) {
        return restore_in_no_place(paths, &args).await;
    }
    let origin = stopped.and_then(|stopped| stopped.origin.as_ref());
    if let Some(origin) = origin
        && crate::terminal::restore_place(&paths.state, origin, caller.env, caller.http).await?
    {
        // The place may resume Shoal, which then carries the restore out.
        return crate::client::queue::await_place(paths, &entry.id).await;
    }
    // Keep the entry from expiring while its place has yet to run.
    let _hold = Hold::start(paths, &entry.id).await;
    let process = (&**paths, caller.env);
    let rerun = async {
        let place = rerun_where_stopped(process, &settings, origin, &args).await?;
        Ok(place.cloned())
    };
    let open = async {
        match space.to_workspace() {
            Some(workspace) => {
                queued::restore_in_background(caller, &settings, &workspace, &args).await
            }
            None => queued::restore_chat(caller, &settings, &space, &args).await,
        }
    };
    run_in_place(ran, rerun, open).await
}

/// Waits for the restore to run in the place `rerun` ran it in, or without
/// one in the place `open` opens for it.
async fn run_in_place(
    ran: Ran,
    rerun: impl Future<Output = Result<Option<Origin>>>,
    open: impl Future<Output = Result<Origin>>,
) -> Result<()> {
    let place = match rerun.await? {
        Some(place) => place,
        None => open.await?,
    };
    ran.wait(&place).await
}

/// Nothing reads the restore's output.
async fn restore_in_no_place(paths: &CommandPaths, args: &[OsString]) -> Result<()> {
    let argv = crate::terminal::shoal_command(paths, args)?;
    let mut restore = tokio::process::Command::new(&argv[0]);
    crate::env::hand_down(restore.as_std_mut());
    let status = (restore.args(&argv[1..]).stdin(std::process::Stdio::null()))
        .status()
        .await
        .context("run the restore")?;
    anyhow::ensure!(status.success(), "the agent's restore failed ({status})");
    Ok(())
}

/// The restore takes over the admitted `entry`'s slot.
fn restore_args(
    space: &Space,
    execution: &ExecutionId,
    entry: &QueueEntry,
    ran: &Ran,
) -> [OsString; 9] {
    [
        "resume".into(),
        space.id.as_str().into(),
        "--execution".into(),
        execution.as_str().into(),
        "--focus".into(),
        "--queue-entry".into(),
        entry.id.as_str().into(),
        "--ran".into(),
        ran.path().into(),
    ]
}

#[cfg(test)]
mod tests;
