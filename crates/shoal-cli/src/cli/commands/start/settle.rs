//! The one way every start settles its launch before sending it: the
//! daemon settles it in a dialogue whose open choices a terminal picks,
//! then the start runs or attaches to the agent of the space it records.
use crate::cli::commands::{resume::Resumes, settling, start::Starts};
use crate::cli::context::CommandContext;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::{Launch, settling::Starts as Settles};
use shoal_protocol::space_names::SpaceSelector;

use super::StartOptions;
use crate::cli::{
    args::{SpaceTargets, create::StartArgs},
    commands::resume,
};

mod arguments;
mod located;
mod machine;

pub(in crate::cli::commands) use located::{launch_args, starting};

/// Refuse what `args` alone refuse, then [`settle`] the launch.
pub(in crate::cli::commands) async fn start<C: Resumes + Starts>(
    ctx: &CommandContext<C>,
    args: StartArgs,
) -> Result<i32> {
    arguments::ensure_nothing_dropped(&args)?;
    let given = Launch {
        directory: crate::cli::ui::current_directory()?,
        ..args.launch()
    };
    settling::check_arguments(ctx, given, Settles::Agent).await?;
    let launch = located::launch(ctx, &args).await?;
    settle(ctx, launch, &StartOptions::of(&args)).await
}

/// The user may resume the stopped agent of the workspace the start goes
/// into instead.
pub(in crate::cli::commands) async fn settle<C: Resumes + Starts>(
    ctx: &CommandContext<C>,
    mut launch: Launch,
    options: &StartOptions,
) -> Result<i32> {
    machine::settle(ctx, &mut launch).await;
    match settling::settle(ctx, &mut launch, Settles::Agent).await? {
        settling::Outcome::Settled(settled) => {
            super::place_settled(ctx, launch, *settled, options).await
        }
        settling::Outcome::Resume(workspace) => {
            resume_agent(ctx, workspace, &launch, options).await
        }
        settling::Outcome::Checked => anyhow::bail!("the daemon settled no start"),
    }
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
