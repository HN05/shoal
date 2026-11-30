//! A start on another joined machine that this terminal shows, attaching to the
//! agent through that machine: one `--machine` names with `--here`, or that
//! the user waits for as `--focus` says, or one whose agent would run here and
//! skip the queue that the hub placed there.
use crate::cli::context::{CommandContext, Context};
use crate::client::output::starts;
use crate::config::Effective;
use anyhow::{Result, ensure};
use shoal_protocol::launches::Launch;
use shoal_protocol::protocol::{Launched, Started};

use super::StartOptions;
use crate::cli::commands::{links, preparation, sessions};

pub(in crate::cli::commands) fn shown_elsewhere(
    ctx: &Context,
    started: (&Launch, bool),
    placed: (Option<&crate::agent::Agent>, &Effective),
    options: &StartOptions,
) -> bool {
    started.0.machine.is_some()
        && (options.here || super::placement::focuses_elsewhere(ctx, started, placed, options))
}

/// A scoped caller is refused, as `shoal attach` refuses it.
pub(in crate::cli::commands) async fn start<C: super::Starts>(
    ctx: &CommandContext<C>,
    mut launch: Launch,
) -> Result<i32> {
    ensure!(
        !crate::process::scoped::inherits_scope(&ctx.paths.state),
        "--here and --focus attach your terminal to the agent on machine {}, as shoal attach does, which workspace processes do not; leave them out to start it there in the background",
        launch.machine.as_deref().unwrap_or_default()
    );
    launch.now = true;
    if !ctx.on_terminal() {
        return super::attach::send(ctx, launch, (false, None), None).await;
    }
    let launched = super::attach::launch_claimed(ctx, launch).await?;
    attach_launched(ctx, launched).await
}

/// Attach this terminal to the agent `launched` started on another machine,
/// once a workspace's preparation there ends. JSON shows the space first, as
/// a start whose agent runs here does.
pub(super) async fn attach_launched<C: super::Starts>(
    ctx: &CommandContext<C>,
    launched: Launched,
) -> Result<i32> {
    ctx.show(starts::Started::Space((*launched.space).clone()), |_| ())?;
    let (space, machine) = (launched.space.id.clone(), launched.machine.clone());
    if let Some(code) = await_preparation(ctx, launched, machine.as_deref()).await? {
        return Ok(code);
    }
    sessions::attach_started(ctx, space, machine.as_deref()).await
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
