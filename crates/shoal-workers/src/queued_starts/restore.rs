//! An admitted restore.
use shoal_protocol::reach::Question;
use std::ffi::OsString;

use anyhow::{Context as _, Result};

use crate::{
    caller::Caller,
    client::connection::CommandPaths,
    model::{QueueEntry, Space},
    places::queued,
    protocol::ConfigTarget,
};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceSelector;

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
    let args = restore_args(&space, execution, entry);
    let agent = stopped.and_then(|stopped| stopped.agent.as_ref());
    if agent.is_some_and(|agent| crate::launch::runs_its_own_way(agent, &settings)) {
        return restore_in_no_place(paths, &args).await;
    }
    let origin = stopped.and_then(|stopped| stopped.origin.as_ref());
    if crate::terminal::queued::rerun_where_stopped((paths, caller.env), &settings, origin, &args)
        .await?
    {
        return Ok(());
    }
    match space.to_workspace() {
        Some(workspace) => {
            queued::restore_in_background(caller, &settings, &workspace, &args).await
        }
        None => queued::restore_chat(caller, &settings, &space, &args).await,
    }
}

/// Run Shoal with `args`, the restore of an agent that runs its own way, as
/// a process of this one that ends once the agent runs; nothing reads its
/// output.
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

/// The `shoal` arguments that restore `execution`, the stopped agent of
/// `space`, for the admitted `entry`, whose slot it takes over.
fn restore_args(space: &Space, execution: &ExecutionId, entry: &QueueEntry) -> [OsString; 7] {
    [
        "resume",
        space.id.as_str(),
        "--execution",
        execution.as_str(),
        "--focus",
        "--queue-entry",
        entry.id.as_str(),
    ]
    .map(OsString::from)
}
