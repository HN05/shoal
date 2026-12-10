//! `shoal start`. Every start settles its launch through one function, sends
//! it, and runs the agent of the space the daemon recorded through one
//! placement.
use super::resume::Resumes;
use crate::cli::context::CommandContext;
use crate::cli::leaf::Prints;
use anyhow::{Result, ensure};

use crate::cli::{args::create::StartArgs, context::Context};

impl crate::cli::leaf::LeafCommand for crate::cli::args::create::StartArgs {
    const PATH: &'static [&'static str] = &["start"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = crate::client::output::starts::Start;
}

/// What a command that starts an agent prints of it: the start, or the
/// queue entry of the agent an attach to it resumes.
pub(in crate::cli::commands) trait Starts:
    Prints<crate::client::output::starts::Started> + Prints<crate::model::QueueEntry>
{
}

impl<C> Starts for C where
    C: Prints<crate::client::output::starts::Started> + Prints<crate::model::QueueEntry>
{
}

pub(super) async fn run<C: Resumes + Starts>(
    ctx: &CommandContext<C>,
    args: StartArgs,
) -> Result<i32> {
    ensure_scope_token(ctx)?;
    settle::start(ctx, args).await
}

/// The daemon would take a process without its scope token for the user: a
/// start would create a space outside its own.
pub(super) fn ensure_scope_token(ctx: &Context) -> Result<()> {
    ensure!(
        ctx.paths.is_scoped() || !ctx.inherits_scope(),
        "workspace processes start and ask agents only with their scope token"
    );
    Ok(())
}

mod attach;
mod detached;
pub(in crate::cli::commands) mod placement;
mod reports;
mod settle;
mod shown;

pub(in crate::cli::commands) use attach::place_settled;
pub(in crate::cli::commands) use detached::leaves_caller;
pub(in crate::cli::commands) use placement::{StartOptions, terminal};
pub(in crate::cli::commands) use reports::report_queued_in;
pub(in crate::cli::commands) use settle::{launch_args, settle, settle_new, starting};
