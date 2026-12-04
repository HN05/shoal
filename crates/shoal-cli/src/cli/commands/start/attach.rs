//! Sending a start whose agent runs in its caller, and the place worker that
//! carries out its plan; [`shoal_workers::starts`] runs them.
use crate::cli::context::{CommandContext, Context};
use anyhow::Result;
use shoal_workers::starts::{self, Placed};

use super::placement::{self, Attach};
use crate::cli::{commands::links, commands::preparation};
use shoal_protocol::hub::placement::Decision;
use shoal_protocol::launches::{Launch, settling::Settled};
use shoal_protocol::protocol::{LaunchAnswer, Launched, Started};

/// Carry out the start the daemon `settled`, on the machine that settled
/// it: show its agent through the other machine it runs on, or send it and
/// run or attach to its agent as the daemon placed it.
pub(in crate::cli::commands) async fn place_settled<C: super::Starts>(
    ctx: &CommandContext<C>,
    mut launch: Launch,
    settled: Settled,
    options: &super::StartOptions,
) -> Result<i32> {
    if let Some(machine) = &settled.machine {
        machine.apply(&mut launch);
    }
    // The hub placed it as it settled, which its report names.
    let placement = (settled.machine).and_then(|machine| machine.placement);
    let sending = Sending { launch, placement };
    let placing = &settled.placing;
    if placing.elsewhere {
        return super::shown::start(ctx, sending).await;
    }
    let mut sending = sending;
    placing.apply(&mut sending.launch);
    send(ctx, sending, (options.wait, settled.agent), placing.attach).await
}

/// The agent runs in this caller as `attach` says, unless the hub placed the
/// start on another machine, which runs it there.
pub(in crate::cli::commands) async fn send<C: super::Starts>(
    ctx: &CommandContext<C>,
    sending: Sending,
    (wait, agent): (bool, Option<crate::agent::Agent>),
    attach: Option<Attach>,
) -> Result<i32> {
    let now = sending.launch.now;
    let mut launched = match launch_claimed(ctx, sending).await? {
        LaunchAnswer::Launched(launched) => *launched,
        LaunchAnswer::Pooled(pooled) => return super::reports::report_pooled(ctx, *pooled),
    };
    let elsewhere = launched.machine.is_some();
    let Some(attach) = attach.filter(|_| placement::attaches(now, elsewhere)) else {
        return report_detached(ctx, launched, (wait, agent)).await;
    };
    if launched.machine.is_some() {
        return attach_elsewhere(ctx, launched).await;
    }
    let placement = launched.placement.take();
    with_placement(ctx, placement, run_here(ctx, launched, attach, agent)).await
}

/// A launch to send, with where the hub placed it as it settled.
pub(in crate::cli::commands) struct Sending {
    pub launch: Launch,
    pub placement: Option<Box<Decision>>,
}

/// Send the launch, which a terminal confirms where other spaces work its
/// issue. It reports where the hub placed it as it settled.
pub(super) async fn launch_claimed(ctx: &Context, sending: Sending) -> Result<LaunchAnswer> {
    let Sending { launch, placement } = sending;
    let mut answer = super::super::claims::claimed(ctx, launch.claim, async |claim| {
        let claimed = Launch {
            claim,
            ..launch.clone()
        };
        crate::client::launches::launch(&ctx.paths, claimed).await
    })
    .await?;
    let settled = placement.map(|decision| *decision);
    match &mut answer {
        LaunchAnswer::Launched(launched) if launched.placement.is_none() => {
            launched.placement = settled;
        }
        LaunchAnswer::Pooled(pooled) if pooled.placement.is_none() => pooled.placement = settled,
        LaunchAnswer::Launched(_) | LaunchAnswer::Pooled(_) => {}
    }
    Ok(answer)
}

/// A workspace's agent runs here once its preparation ends, unless it waits for
/// other work or disk space, which leaves the agent to the queue.
async fn run_here<C: super::Starts>(
    ctx: &CommandContext<C>,
    launched: Launched,
    attach: Attach,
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
    let placement = launched.placement.take();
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
        let started = async { super::reports::report_started(ctx, launched) };
        return with_placement(ctx, placement, started).await;
    }
    let placement = launched.placement.clone();
    let reported = preparation::report_launched(ctx, launched, (wait, agent));
    with_placement(ctx, placement, reported).await
}

/// Text reports the machine the hub placed the start on before `start`,
/// which may give the agent the terminal. JSON reports it after, so a
/// start's first document stays its space.
async fn with_placement<C: super::Starts>(
    ctx: &CommandContext<C>,
    placement: Option<Decision>,
    start: impl Future<Output = Result<i32>>,
) -> Result<i32> {
    if let Some(decision) = placement.as_ref().filter(|_| !ctx.json) {
        super::reports::report_placement(ctx, decision)?;
    }
    let code = start.await?;
    if let Some(decision) = placement.as_ref().filter(|_| ctx.json) {
        super::reports::report_placement(ctx, decision)?;
    }
    Ok(code)
}
