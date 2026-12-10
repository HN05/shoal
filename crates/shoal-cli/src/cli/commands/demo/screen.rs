use anyhow::Result;
use shoal_workers::hosting;

use super::lookup::named;
use crate::cli::{
    args::sessions::{DemoScreenArgs, DemoSendArgs},
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::demo::{Screen, Sent};
use shoal_protocol::demos::{DemoUse, last_lines};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for DemoScreenArgs {
    const PATH: &'static [&'static str] = &["demo", "screen"];
    const EFFECT: Effect = Effect::Read;
    type Output = Screen;
}

impl LeafCommand for DemoSendArgs {
    const PATH: &'static [&'static str] = &["demo", "send"];
    const EFFECT: Effect = Effect::Action;
    type Output = Sent;
}

pub(super) async fn screen(
    ctx: &CommandContext<DemoScreenArgs>,
    workspace: Option<SpaceSelector>,
    name: &str,
    lines: usize,
) -> Result<i32> {
    let demo = named(ctx, workspace, name, DemoUse::Watch).await?;
    let screen = hosting::demo_screen(&demo.launch).await?;
    let text = last_lines(&screen, lines).unwrap_or_default();
    let shown = Screen {
        name: name.to_owned(),
        screen: text.clone(),
    };
    ctx.show(shown, |_| outln!("{text}"))?;
    Ok(0)
}

pub(super) async fn send(
    ctx: &CommandContext<DemoSendArgs>,
    workspace: Option<SpaceSelector>,
    name: &str,
    keys: &str,
) -> Result<i32> {
    let demo = named(ctx, workspace, name, DemoUse::Operate).await?;
    hosting::send_demo_keys(&demo.launch, keys).await?;
    ctx.emit(&format!("Sent to demo {name}"), Sent { sent: true })?;
    Ok(0)
}
