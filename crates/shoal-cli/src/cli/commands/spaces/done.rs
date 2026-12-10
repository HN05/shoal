use crate::cli::args::coordination::DoneArgs;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::spaces::Done as Finished;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::assignments::Done;
use shoal_protocol::reach::Question;

use crate::cli::{
    context::Context,
    ui::{self, Acting, Fallback},
};
use crate::client::assignments;
use crate::client::output::spaces::{self, Withdrawn};
use shoal_protocol::space_names::SpaceSelector;

async fn selected(ctx: &Context, space: Option<SpaceSelector>) -> Result<Selected> {
    let marking = marking();
    let space = ui::select_space(ctx, space, Fallback::CurrentDirectory(&marking)).await?;
    Ok(
        match crate::client::spaces::present_space(&ctx.paths, &space, Question::Control)
            .await?
            .map(crate::model::Space::into_workspace)
        {
            Some(Err(chat)) => Selected::Chat(chat.id),
            _ => Selected::Workspace(space),
        },
    )
}

enum Selected {
    Chat(SpaceId),
    Workspace(SpaceSelector),
}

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
    let space = ui::select_space(ctx, space, Fallback::CurrentDirectory(&undoing)).await?;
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
    let selected = selected(ctx, space).await?;
    let space = match &selected {
        Selected::Chat(chat) => SpaceSelector::id(chat),
        Selected::Workspace(workspace) => workspace.clone(),
    };
    let completion = assignments::mark_done(space, done).send(&ctx.paths).await?;
    let message = match selected {
        Selected::Chat(_) if completion.cleanup => {
            "Chat marked done; cleanup requested. Its agent may stop and the chat may be removed."
                .to_owned()
        }
        Selected::Chat(_) => "Chat marked done; no cleanup requested.".to_owned(),
        Selected::Workspace(_) => spaces::workspace_done(&completion),
    };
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
