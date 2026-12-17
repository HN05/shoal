//! `label create` and `label edit`: changing one of a repository's own
//! labels, or proposing the change.
use anyhow::Result;

use crate::{
    cli::{
        args::repository::{LabelCreateArgs, LabelEditArgs},
        commands::items::select_repo_context,
        context::CommandContext,
        leaf::{Effect, LeafCommand, Prints},
    },
    forge::conventions::labels::change::{LabelEdit, NewLabel},
};
use shoal_protocol::links::label::{Changed, LabelChange, LabelOutcome};

impl LeafCommand for LabelCreateArgs {
    const PATH: &'static [&'static str] = &["label", "create"];
    const EFFECT: Effect = Effect::Action;
    type Output = LabelOutcome;
}

impl LeafCommand for LabelEditArgs {
    const PATH: &'static [&'static str] = &["label", "edit"];
    const EFFECT: Effect = Effect::Action;
    type Output = LabelOutcome;
}

pub(in crate::cli::commands) async fn create(
    ctx: &CommandContext<LabelCreateArgs>,
    args: LabelCreateArgs,
) -> Result<i32> {
    let change = LabelChange::Create(NewLabel {
        name: args.name,
        color: args.color,
        description: args.description,
        exclusive: args.exclusivity.requested(),
    });
    change_label(ctx, args.repo.name, change, "Created").await
}

pub(in crate::cli::commands) async fn edit(
    ctx: &CommandContext<LabelEditArgs>,
    args: LabelEditArgs,
) -> Result<i32> {
    let edit = LabelEdit {
        name: args.name,
        color: args.color,
        description: args.description,
        exclusive: args.exclusivity.requested(),
    };
    let change = LabelChange::Edit {
        name: args.label,
        edit,
    };
    change_label(ctx, args.repo.name, change, "Edited").await
}

async fn change_label<C: Prints<LabelOutcome>>(
    ctx: &CommandContext<C>,
    repo: Option<String>,
    change: LabelChange,
    done: &str,
) -> Result<i32> {
    let target = select_repo_context(ctx, repo).await?;
    let changing = crate::client::items::change_label(target, change).send(&ctx.paths);
    let outcome = ctx.progress("Changing the label", changing).await?;
    let text = match &outcome {
        LabelOutcome::Changed(Changed { label }) => format!("{done} label {}", label.described()),
        LabelOutcome::Proposed(proposed) => format!(
            "Label change proposed for approval {}: the user decides whether Shoal makes it, and the decision arrives as a message.",
            proposed.proposed.number.approval()
        ),
    };
    ctx.emit(&text, outcome)?;
    Ok(0)
}
