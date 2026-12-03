//! The one way every start settles its launch before sending it: the
//! daemon settles it in a dialogue whose open choices a terminal picks,
//! then the start runs or attaches to the agent of the space it records.
use crate::cli::commands::{resume::Resumes, settling, start::Starts};
use crate::cli::context::CommandContext;
use anyhow::{Result, bail};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::launches::{
    Launch,
    settling::{Settled, Starts as Settles},
};
use shoal_protocol::space_names::SpaceSelector;

use super::StartOptions;
use crate::cli::{
    args::{SpaceTargets, create::StartArgs},
    commands::resume,
};

mod arguments;
mod located;
mod machine;
#[cfg(test)]
mod tests;

pub(in crate::cli::commands) use located::{launch_args, starting};

/// Refuse what `args` alone refuse, then [`settle`] the launch.
pub(in crate::cli::commands) async fn start<C: Resumes + Starts>(
    ctx: &CommandContext<C>,
    args: StartArgs,
) -> Result<i32> {
    arguments::ensure_nothing_dropped(&args)?;
    let launch = located::launch(ctx, &args)?;
    settle(ctx, launch, &StartOptions::of(&args)).await
}

/// The user may resume the stopped agent of the workspace the start goes
/// into instead.
pub(in crate::cli::commands) async fn settle<C: Resumes + Starts>(
    ctx: &CommandContext<C>,
    mut launch: Launch,
    options: &StartOptions,
) -> Result<i32> {
    let given = launch.clone();
    let mut skipped = Vec::new();
    loop {
        let settled = match settled(ctx, &mut launch, options, &skipped).await? {
            settling::Outcome::Settled(settled) => settled,
            settling::Outcome::Resume(workspace) => {
                return resume_agent(ctx, workspace, &launch, options).await;
            }
        };
        match send(ctx, &launch, *settled, options).await? {
            Sent::Done(code) => return Ok(code),
            Sent::DroppedOut(machine) => {
                skipped.push(machine);
                forget_settled_answers(&mut launch, &given);
            }
        }
    }
}

/// [`settle`] a launch that creates its space, which has no stopped agent
/// to resume.
pub(in crate::cli::commands) async fn settle_new<C: Starts>(
    ctx: &CommandContext<C>,
    mut launch: Launch,
    options: &StartOptions,
) -> Result<i32> {
    let given = launch.clone();
    let mut skipped = Vec::new();
    loop {
        let settled = match settled(ctx, &mut launch, options, &skipped).await? {
            settling::Outcome::Settled(settled) => settled,
            settling::Outcome::Resume(_) => {
                bail!("a start that creates its space resumes no agent")
            }
        };
        match send(ctx, &launch, *settled, options).await? {
            Sent::Done(code) => return Ok(code),
            Sent::DroppedOut(machine) => {
                skipped.push(machine);
                forget_settled_answers(&mut launch, &given);
            }
        }
    }
}

/// Takes back the answers the machine that dropped out offered, its mode,
/// agent, branch and stopped agent, so the machine placement chooses next
/// offers its own. What every machine reads alike, such as the repository
/// and the spaces the start names, stays answered.
fn forget_settled_answers(launch: &mut Launch, given: &Launch) {
    launch.mode = given.mode.clone();
    launch.agent = given.agent.clone();
    launch.branch = given.branch.clone();
    launch.replace = given.replace;
}

/// How sending a settled start ended.
enum Sent {
    Done(i32),
    /// The machine the hub's placement chose dropped out before the start
    /// reached it, so the start settles again without it.
    DroppedOut(MemberId),
}

async fn send<C: Starts>(
    ctx: &CommandContext<C>,
    launch: &Launch,
    settled: Settled,
    options: &StartOptions,
) -> Result<Sent> {
    let placed = (settled.machine.as_ref())
        .filter(|machine| machine.placement.is_some())
        .map(|machine| machine.id.clone());
    match (
        super::place_settled(ctx, launch.clone(), settled, options).await,
        placed,
    ) {
        (Err(error), Some(machine)) if crate::client::connection::dropped_out(&error) => {
            Ok(Sent::DroppedOut(machine))
        }
        (sent, _) => sent.map(Sent::Done),
    }
}

/// `skipped` names the machines placed starts dropped out of.
async fn settled<C>(
    ctx: &CommandContext<C>,
    launch: &mut Launch,
    options: &StartOptions,
    skipped: &[MemberId],
) -> Result<settling::Outcome> {
    machine::settle(ctx, launch).await;
    let terminal = super::terminal(ctx, options);
    settling::settle(ctx, launch, (Settles::Agent, skipped), terminal).await
}

async fn resume_agent<C: Resumes>(
    ctx: &CommandContext<C>,
    workspace: SpaceId,
    launch: &Launch,
    options: &StartOptions,
) -> Result<i32> {
    let targets = SpaceTargets {
        space: vec![SpaceSelector::Id(workspace)],
        ..SpaceTargets::default()
    };
    let resumed = resume::Options {
        execution: None,
        now: launch.now,
        focus: options.focus,
        change: None,
    };
    resume::run(ctx, targets, resumed).await
}
