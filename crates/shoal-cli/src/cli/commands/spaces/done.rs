use crate::cli::args::coordination::DoneArgs;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::spaces::Done as Finished;
use anyhow::Result;
use shoal_protocol::assignments::Done;

use crate::cli::ui::{self, Acting, Fallback};
use crate::client::assignments;
use crate::client::output::spaces::{self, Withdrawn};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for DoneArgs {
    const PATH: &'static [&'static str] = &["done"];
    const EFFECT: Effect = Effect::Action;
    type Output = Finished;
}

pub(in crate::cli::commands) async fn undone(
    ctx: &CommandContext<DoneArgs>,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let undoing = undoing();
    let space = ui::select_space(ctx, space, Fallback::Picker(&undoing)).await?;
    let withdrawn = assignments::undo_done(space.clone())
        .send(&ctx.paths)
        .await?;
    ctx.emit(
        "Completion withdrawn; run shoal done when finished.",
        Withdrawn { withdrawn },
    )?;
    Ok(0)
}

pub(in crate::cli::commands) async fn done(
    ctx: &CommandContext<DoneArgs>,
    space: Option<SpaceSelector>,
    done: Done,
) -> Result<i32> {
    let marking = marking();
    let space = ui::select_space(ctx, space, Fallback::Picker(&marking)).await?;
    let completion = assignments::mark_done(space, done).send(&ctx.paths).await?;
    let message = spaces::marked_done(&completion);
    ctx.emit(&message, completion)?;
    Ok(0)
}

/// How it completes decides nothing of which spaces it reaches.
pub(in crate::cli::commands) fn marking() -> Acting {
    Acting::request(|space| assignments::mark_done(space, Done::default()))
}

pub(in crate::cli::commands) fn undoing() -> Acting {
    Acting::request(assignments::undo_done)
}
