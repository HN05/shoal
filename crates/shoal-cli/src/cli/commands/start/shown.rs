//! A start on another joined machine that this terminal shows, attaching to the
//! agent through that machine: one `--machine` names with `--here`, or one
//! that would open focused here, which the user waits for, wherever
//! `--machine` or the hub sent it.
use crate::cli::context::CommandContext;
use crate::client::output::starts;
use anyhow::{Result, ensure};
use shoal_protocol::protocol::{LaunchAnswer, Launched, Started};

use crate::cli::commands::{links, preparation, sessions};

/// A scoped caller is refused, as `shoal attach` refuses it.
pub(in crate::cli::commands) async fn start<C: super::Starts>(
    ctx: &CommandContext<C>,
    mut sending: super::attach::Sending,
) -> Result<i32> {
    let launch = &mut sending.launch;
    ensure!(
        !ctx.inherits_scope(),
        "--here and --focus attach your terminal to the agent on machine {}, as shoal attach does, which workspace processes do not; leave them out to start it there in the background",
        launch.machine.as_deref().unwrap_or_default()
    );
    launch.now = true;
    if !ctx.on_terminal() {
        return super::attach::send(ctx, sending, (false, None), None).await;
    }
    match super::attach::launch_claimed(ctx, sending).await? {
        LaunchAnswer::Launched(launched) => attach_launched(ctx, *launched).await,
        LaunchAnswer::Pooled(pooled) => super::reports::report_pooled(ctx, *pooled),
    }
}

/// Attach this terminal to the agent `launched` started on another machine,
/// once a workspace's preparation there ends, or report one that runs in an
/// app as a background start. JSON shows the space first, as a start whose
/// agent runs here does.
pub(super) async fn attach_launched<C: super::Starts>(
    ctx: &CommandContext<C>,
    launched: Launched,
) -> Result<i32> {
    let queued = launched.entry.as_ref().map(|entry| &entry.agent);
    if runs_in_app((queued, launched.space.agent.as_ref())) {
        return super::attach::report_detached(ctx, launched, (false, None)).await;
    }
    ctx.show(starts::Started::Space((*launched.space).clone()), |_| ())?;
    let (space, machine) = (launched.space.id.clone(), launched.machine.clone());
    let entry = launched.entry.clone();
    if let Some(code) = await_preparation(ctx, launched, machine.as_deref()).await? {
        return Ok(code);
    }
    if let (Some(machine), Some(entry)) = (machine.as_deref(), entry) {
        return sessions::attach_started_entry(ctx, space, machine, *entry).await;
    }
    sessions::attach_started(ctx, space, machine.as_deref()).await
}

/// Whether the agent the other machine answered with runs in an app that
/// gives the terminal no session to attach to. That machine picks the agent of
/// a start that names none, so only its answer tells. The `queued` entry's
/// agent comes first: an existing workspace's `recorded` agent is the one it
/// had before the launch.
fn runs_in_app(
    (queued, recorded): (Option<&crate::agent::Agent>, Option<&crate::agent::Agent>),
) -> bool {
    queued
        .or(recorded)
        .and_then(crate::agents::chat_place)
        .is_some()
}

async fn await_preparation<C: super::Starts>(
    ctx: &CommandContext<C>,
    launched: Launched,
    machine: Option<&str>,
) -> Result<Option<i32>> {
    match &launched.start {
        Started::Preparing {
            operation: Some(_), ..
        } => {
            let started = preparation::workspace_start(launched)?;
            preparation::prepared_on(ctx, started, machine).await?;
            Ok(None)
        }
        Started::Preparing {
            operation: None, ..
        } => preparation::report_launched(ctx, launched, (false, None))
            .await
            .map(Some),
        Started::Queued { .. } | Started::Worker | Started::Detached(_) => {
            links::print_warnings(&launched.warnings);
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests;
