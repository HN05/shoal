use anyhow::Result;
use shoal_protocol::{demos::Screen, space_names::SpaceSelector};

use crate::cli::{
    args::sessions::DemoScreenArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
    ui::{self, Acting, Fallback},
};
use crate::client::demos;

impl LeafCommand for DemoScreenArgs {
    const PATH: &'static [&'static str] = &["demo", "screen"];
    const EFFECT: Effect = Effect::Read;
    type Output = Screen;
}

pub(super) async fn screen(
    ctx: &CommandContext<DemoScreenArgs>,
    workspace: Option<SpaceSelector>,
    name: String,
    lines: usize,
) -> Result<i32> {
    let acting = reading(&name, lines);
    let id = ui::select_workspace(ctx, workspace, Fallback::Picker(&acting)).await?;
    let shown = demos::screen(id, name, lines).send(&ctx.paths).await?;
    ctx.show(shown, |shown| outln!("{}", shown.screen))?;
    Ok(0)
}

pub(super) fn reading(name: &str, lines: usize) -> Acting {
    let name = name.to_owned();
    Acting::request(move |workspace| demos::screen(workspace, name.clone(), lines))
}
