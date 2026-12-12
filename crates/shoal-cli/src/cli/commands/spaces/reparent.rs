use anyhow::Result;

use crate::cli::{
    args::space::ReparentArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
    ui,
};
use shoal_protocol::model::Reparented;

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
    if moved.changed {
        format!(
            "Moved {name} and the spaces below it from {} to {}",
            moved.from.place_below(),
            moved.to.place_below()
        )
    } else if moved.to.id.is_root() {
        format!("{name} is top-level already")
    } else {
        format!("{name} is below {} already", moved.to.name)
    }
}

#[cfg(test)]
mod tests;
