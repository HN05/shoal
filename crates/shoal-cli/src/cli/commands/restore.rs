use crate::cli::{args::sessions::RestoreArgs, context::CommandContext};
use anyhow::{Result, ensure};

use super::resume;
use crate::client::output::{restore::Reopened, resume::Queued};
use crate::model::RemovedSpace;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_protocol::space_names::SpaceSelector;

impl crate::cli::leaf::LeafCommand for RestoreArgs {
    const PATH: &'static [&'static str] = &["restore"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = crate::client::output::restore::Restored;
}

pub(super) enum Action {
    Checkpoint(Option<CheckpointNumber>),
    /// Reopen the removed spaces named, or picked, resuming their agents as
    /// `resume` says, or leaving them saved without it.
    Reopen {
        parent: Option<SpaceSelector>,
        resume: Option<resume::Options>,
    },
}

pub(super) async fn run(
    ctx: &CommandContext<RestoreArgs>,
    spaces: Vec<SpaceSelector>,
    action: Action,
) -> Result<i32> {
    match action {
        Action::Checkpoint(checkpoint) => checkpoints::run(ctx, spaces, checkpoint).await,
        Action::Reopen { parent, resume } => match targets::removed(ctx, spaces).await? {
            Some(removed) => reopen(ctx, removed, parent, resume).await,
            None => Ok(0),
        },
    }
}

/// An error once one opened names those opened before it.
async fn reopen(
    ctx: &CommandContext<RestoreArgs>,
    removed: Vec<RemovedSpace>,
    parent: Option<SpaceSelector>,
    resume: Option<resume::Options>,
) -> Result<i32> {
    if ctx.inherits_scope() {
        resume::ensure_queued(ctx)?;
    }
    if resume.as_ref().is_some_and(|options| options.focus) {
        ensure_one_agent(&removed)?;
    }
    if removed.len() > 1
        && let Some(parent) = &parent
    {
        targets::check_placements(ctx, &removed, parent).await?;
    }
    let reopened = reopen::reopen_each(ctx, &removed, parent.as_ref()).await?;
    let reopening = reopen::Reopening::of(&reopened);
    let resumed = match resume {
        Some(options) => resume::reopened(ctx, reopened, options).await,
        None => report_reopened(ctx, reopened),
    };
    resumed.map_err(|error| reopening.explain(error))
}

fn report_reopened(ctx: &CommandContext<RestoreArgs>, reopened: Vec<Reopened>) -> Result<i32> {
    let reopened = Queued {
        reopened,
        ..Queued::default()
    };
    resume::reports::queued(ctx, &reopened)?;
    Ok(0)
}

/// Refuse `--focus`, which resumes one agent in this terminal, unless one of
/// the `removed` spaces saved agents, before any opens again.
fn ensure_one_agent(removed: &[RemovedSpace]) -> Result<()> {
    let with_agents = (removed.iter())
        .filter(|space| shoal_workers::reopening::saves_agents(space))
        .count();
    ensure!(with_agents == 1, "--focus resumes the agent of one space");
    Ok(())
}

mod checkpoints;
mod discard;
pub(super) mod import;
pub(super) mod reopen;
mod targets;
pub(super) mod worktrees;

pub(super) use checkpoints::{checkpoint, returning, taking};
pub(super) use discard::run as discard;

#[cfg(test)]
mod tests;
