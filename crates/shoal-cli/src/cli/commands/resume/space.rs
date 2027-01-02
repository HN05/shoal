use super::Resumes;
use crate::cli::{context::CommandContext, leaf::Prints};
use crate::client::output::starts::Started;
use crate::env::Launch;
use anyhow::{Context as _, Result, ensure};

use super::reports::{self, Reporting};
use super::{anew, changed, fresh};
use crate::execution::recovery::LastSessionExt as _;
use crate::{
    cli::context::Context,
    config::permissions::PermissionChange,
    execution::recovery::{LastSession, Recovery, SavedCommand, changes::Change},
    model::Space,
};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::saved::ClaimedSaved;
use shoal_protocol::space_names::SpaceSelector;
use shoal_workers::execution::{RestoreFrom, Restored};
use shoal_workers::resume::{
    self, commands,
    space::{Choice, Restore},
};

/// An agent whose wrapper waits to restore it starts there at once.
pub(super) async fn here<C: Resumes>(
    ctx: &CommandContext<C>,
    space: SpaceSelector,
    execution: Option<ExecutionId>,
    change: Option<&PermissionChange>,
) -> Result<i32> {
    let space = present_space(ctx, &space).await?;
    let reporting = Reporting(ctx);
    let execution = execution.as_ref();
    let choice = resume::space::choose(ctx.caller(), space, execution, change, &reporting);
    match choice.await? {
        Choice::Commands(report) => {
            reports::commands_only(ctx, &report)?;
            Ok(0)
        }
        Choice::Queued(queued) => reports::resumed(ctx, &queued),
        Choice::Restore(chosen) => restore_claimed(ctx, *chosen).await,
    }
}

pub(super) async fn present_space(ctx: &Context, selector: &SpaceSelector) -> Result<Space> {
    resume::space::present_space(&ctx.paths, selector).await
}

/// Claim the agent `chosen` names from the daemon, with the stopped commands
/// no other restore holds, and restore it, releasing what it claimed when
/// the restore fails.
async fn restore_claimed<C: Prints<Started>>(
    ctx: &CommandContext<C>,
    chosen: Restore,
) -> Result<i32> {
    let Restore {
        space,
        picked,
        last_session,
    } = chosen;
    let selector = SpaceSelector::id(&space.id);
    // The claim ends with this process, which runs the restore.
    let claimant = shoal_core::process::identity::capture(std::process::id())?
        .context("this process has no identity to hold the restore's claim")?;
    let claim = crate::client::saved::claim(&ctx.paths, selector.clone(), picked.id, claimant);
    let ClaimedSaved { agent, commands } = claim.await?;
    tell_restoring(&agent, last_session);
    let claimed = std::iter::once(agent.execution.clone())
        .chain(commands.iter().map(|command| command.id.clone()))
        .collect();
    let name = agent.agent.clone();
    let restored = (restore(ctx, &space, agent, commands).await)
        .with_context(|| format!("the restore of {name} failed"));
    if restored.is_err() {
        let released = crate::client::saved::release(selector, claimed).send(&ctx.paths);
        if let Err(error) = released.await {
            eprintln!("warning: the agent's restore stays claimed: {error:#}");
        }
    }
    restored
}

fn tell_restoring(agent: &LastSession, last_session: bool) {
    let cause = (agent.stop.as_ref()).and_then(|stop| stop.cause.as_ref());
    match (last_session, cause) {
        _ if agent.starts_fresh() => {}
        (false, Some(cause)) => reports::restoring(&agent.agent, cause),
        (true, _) if !agent.moved && agent.handoff.is_none() => reports::continuing(&agent.agent),
        _ => {}
    }
}

/// The caller claimed the stopped `commands`, which the daemon forgets with
/// the agent once it runs.
async fn restore<C: Prints<Started>>(
    ctx: &CommandContext<C>,
    space: &Space,
    session: LastSession,
    commands: Vec<SavedCommand>,
) -> Result<i32> {
    if session.starts_fresh() {
        return fresh::start_fresh(ctx, space, session, commands).await;
    }
    let handoff = commands::handoff(&commands);
    let mut restores = vec![session.execution.clone()];
    if let Some(change) = Change::of(&session) {
        restores.extend(commands.into_iter().map(|command| command.id));
        let handoff = handoff.as_deref();
        return changed::start_changed(ctx, space, session, change, handoff, restores).await;
    }
    let selector = SpaceSelector::id(&space.id);
    let saved = session.session.as_ref();
    if RestoreFrom::look_up_in(ctx.caller(), space, &session.agent, saved).await
        == RestoreFrom::FirstLaunch
    {
        return anew::start_anew(ctx, space, session, restores, commands).await;
    }
    let taken: Vec<ExecutionId> = (restores.iter().cloned())
        .chain(commands.iter().map(|command| command.id.clone()))
        .collect();
    let resumed = (&session, handoff.as_deref(), taken);
    let through_launch = resume::launch::resume_through_launch(ctx.caller(), ctx, space, resumed);
    if let Some(code) = through_launch.await? {
        return Ok(code);
    }
    let home = shoal_workers::homes::records(&ctx.paths, &selector).await?;
    let restored = Restored {
        agent: &session.agent,
        model: &session.model,
        mode: &session.mode,
        narrowing: session.narrowing,
        session: session.session.as_ref(),
    };
    let recovery = shoal_workers::execution::resolve_trusted(
        ctx.caller(),
        &home,
        restored,
        handoff.as_deref(),
        session.ending(),
    )
    .await?;
    if !commands.is_empty() && !recovery.handoff_delivered {
        reports::commands_not_told(space, &commands);
    }
    restores.extend(commands.into_iter().map(|command| command.id));
    launch(ctx, space, recovery, restores).await
}

async fn launch(
    ctx: &Context,
    space: &Space,
    recovery: Recovery,
    restores: Vec<ExecutionId>,
) -> Result<i32> {
    ensure!(
        !recovery.command.is_empty(),
        "configure [agents.profiles.{}] resume_command with a session restore command",
        recovery.agent
    );
    if !recovery.automatic {
        ensure!(
            ctx.on_terminal(),
            "session picker requires a terminal; configure [agents.profiles.{}] resume_command for noninteractive recovery",
            recovery.agent
        );
    }
    let source = restore_source(&ctx.launch);
    resume::launch::run_restore(ctx.caller(), space, recovery, (restores, source)).await
}

/// The queue decided the interaction of a restore it started for an admitted
/// entry, which `launch` takes the slot of; otherwise the user runs it here.
fn restore_source(launch: &Launch) -> Option<shoal_protocol::launches::LaunchSource> {
    (launch.queue_entry.is_none()).then_some(shoal_protocol::launches::LaunchSource::Manual)
}

#[cfg(test)]
mod tests;
