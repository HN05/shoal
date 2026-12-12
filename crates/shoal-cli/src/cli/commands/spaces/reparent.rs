use anyhow::Result;

use crate::cli::{
    args::space::ReparentArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
    ui,
};
use shoal_protocol::model::{Reparented, SpaceRef};

impl LeafCommand for ReparentArgs {
    const PATH: &'static [&'static str] = &["reparent"];
    const EFFECT: Effect = Effect::Action;
    type Output = Reparented;
}

pub(in crate::cli::commands) async fn reparent(
    ctx: &CommandContext<ReparentArgs>,
    args: ReparentArgs,
) -> Result<i32> {
    let space = ui::named_current(ctx, args.space).await?;
    let parent = ui::named_current(ctx, args.parent).await?;
    let reparented = crate::client::spaces::reparent_space(space, parent)
        .send(&ctx.paths)
        .await?;
    ctx.show(*reparented, |moved| outln!("{}", moved_line(moved)))?;
    Ok(0)
}

fn moved_line(moved: &Reparented) -> String {
    let name = &moved.space.name;
    match (moved.changed, &moved.to) {
        (true, to) => format!(
            "Moved {name} and the spaces below it from {} to {}",
            place(moved.from.as_ref()),
            place(to.as_ref())
        ),
        (false, Some(parent)) => format!("{name} is below {} already", parent.name),
        (false, None) => format!("{name} is top-level already"),
    }
}

fn place(parent: Option<&SpaceRef>) -> String {
    match parent {
        Some(parent) => format!("below {}", parent.name),
        None => "the top level".to_owned(),
    }
}

#[cfg(test)]
mod tests;
