//! Sending a start whose agent runs in its caller, and the place worker that
//! carries out its plan; [`shoal_workers::starts`] runs them.
use crate::cli::context::{CommandContext, Context};
use anyhow::Result;
use shoal_workers::starts::{self, Placed};

use super::placement::{self, Attach, SettledStart};
use crate::{
    cli::{commands::links, commands::preparation},
    config::Effective,
};
use shoal_protocol::hub::placement::Decision;
use shoal_protocol::launches::{Launch, settling::Settled};
use shoal_protocol::protocol::{Launched, Started};

/// Place the agent of the start the daemon `settled`, under the settings
/// it runs under.
pub(in crate::cli::commands) async fn place_settled<C: super::Starts>(
    ctx: &CommandContext<C>,
    launch: Launch,
    settled: Settled,
    options: &super::StartOptions,
) -> Result<i32> {
    let settings = shoal_workers::settings::of(&ctx.paths, settled.target).await?;
    let settled_start = SettledStart {
        mode: &settled.mode,
        issue_linked: settled.issue_linked,
        agent: settled.agent.as_ref(),
    };
    place(ctx, launch, settled_start, &settings, options).await
}

pub(in crate::cli::commands) async fn place<C: super::Starts>(
    ctx: &CommandContext<C>,
    mut launch: Launch,
    settled: SettledStart<'_>,
    settings: &Effective,
    options: &super::StartOptions,
) -> Result<i32> {
    let agent = (launch.agent.clone())
        .or_else(|| settled.agent.cloned())
        .or_else(|| settings.agent.default.clone());
    let started = (&launch, settled);
    if super::shown::shown_elsewhere(ctx, started, (agent.as_ref(), settings), options) {
        return super::shown::start(ctx, launch).await;
    }
    let attach = placement::attach(ctx, started, agent.as_ref(), settings, options);
    let placed = (attach, agent.as_ref());
    super::place_agent(ctx, (&mut launch, settled), placed, settings, options)?;
    send(
        ctx,
        launch,
        (options.wait, agent),
        attach.zip(Some(settings)),
    )
    .await
}

/// The agent runs in this caller as `attach` says, unless the hub placed the
/// start on another machine, which runs it there.
pub(in crate::cli::commands) async fn send<C: super::Starts>(
    ctx: &CommandContext<C>,
    launch: Launch,
    (wait, agent): (bool, Option<crate::agent::Agent>),
    attach: Option<(Attach, &Effective)>,
) -> Result<i32> {
    let now = launch.now;
    let mut launched = launch_claimed(ctx, launch).await?;
    let elsewhere = launched.machine.is_some();
    let Some(attach) = attach.filter(|_| placement::attaches(now, elsewhere)) else {
        return report_detached(ctx, launched, (wait, agent)).await;
    };
    if launched.machine.is_some() {
        return attach_elsewhere(ctx, launched).await;
    }
    let placement = (launched.placement.take(), launched.unplaced);
    with_placement(ctx, placement, run_here(ctx, launched, attach, agent)).await
}

/// Send `launch`, which a terminal confirms where other spaces work its
/// issue.
pub(super) async fn launch_claimed(ctx: &Context, launch: Launch) -> Result<Launched> {
    super::super::claims::claimed(ctx, launch.claim, async |claim| {
        let claimed = Launch {
            claim,
            ..launch.clone()
        };
        crate::client::launches::launch(&ctx.paths, claimed).await
    })
    .await
}

/// A workspace's agent runs here once its preparation ends, unless it waits for
/// other work or disk space, which leaves the agent to the queue.
async fn run_here<C: super::Starts>(
    ctx: &CommandContext<C>,
    launched: Launched,
    attach: (Attach, &Effective),
    agent: Option<crate::agent::Agent>,
) -> Result<i32> {
    match &launched.start {
        Started::Detached(_) => super::reports::report_started(ctx, launched),
        // A preparation that waits for other work or disk space leaves the
        // agent to the queue's start once it is done.
        Started::Preparing {
            operation: None, ..
        } => preparation::report_launched(ctx, launched, (false, agent)).await,
        _ => {
            links::print_warnings(&launched.warnings);
            starts::run(ctx, Placed::of(launched), attach).await
        }
    }
}

/// The terminal attaches to the agent the other machine started detached, as
/// `--machine` with `--here` does. Only a terminal's launch goes there.
async fn attach_elsewhere<C: super::Starts>(
    ctx: &CommandContext<C>,
    mut launched: Launched,
) -> Result<i32> {
    let placement = (launched.placement.take(), launched.unplaced);
    with_placement(ctx, placement, super::shown::attach_launched(ctx, launched)).await
}

/// JSON puts the placement inside a chat's launch.
pub(super) async fn report_detached<C: super::Starts>(
    ctx: &CommandContext<C>,
    launched: Launched,
    (wait, agent): (bool, Option<crate::agent::Agent>),
) -> Result<i32> {
    if let Started::Queued { .. } | Started::Detached(_) = &launched.start {
        let placement = launched.placement.clone().filter(|_| !ctx.json);
        let placement = (placement, launched.unplaced);
        let started = async { super::reports::report_started(ctx, launched) };
        return with_placement(ctx, placement, started).await;
    }
    let placement = (launched.placement.clone(), launched.unplaced);
    let reported = preparation::report_launched(ctx, launched, (wait, agent));
    with_placement(ctx, placement, reported).await
}

/// Text reports the machine the hub placed the start on, or that it waits
/// `unplaced` in the hub's pool, before `start`, which may give the agent
/// the terminal. JSON reports it after, so a start's first document stays
/// its space.
async fn with_placement<C: super::Starts>(
    ctx: &CommandContext<C>,
    (placement, unplaced): (Option<Decision>, bool),
    start: impl Future<Output = Result<i32>>,
) -> Result<i32> {
    if let Some(decision) = placement.as_ref().filter(|_| !ctx.json) {
        super::reports::report_placement(ctx, decision, unplaced)?;
    }
    let code = start.await?;
    if let Some(decision) = placement.as_ref().filter(|_| ctx.json) {
        super::reports::report_placement(ctx, decision, unplaced)?;
    }
    Ok(code)
}
