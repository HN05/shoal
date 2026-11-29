//! `shoal demo screen` and `shoal demo send`.
use anyhow::Result;
use shoal_workers::hosting;

use super::lookup::named;
use crate::cli::{
    args::sessions::{DemoScreenArgs, DemoSendArgs},
    context::CommandContext,
    leaf::LeafCommand,
};
use crate::client::output::demo::{Screen, Sent};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for DemoScreenArgs {
    const PATH: &'static [&'static str] = &["demo", "screen"];
    type Output = Screen;
}

impl LeafCommand for DemoSendArgs {
    const PATH: &'static [&'static str] = &["demo", "send"];
    type Output = Sent;
}

pub(super) async fn screen(
    ctx: &CommandContext<DemoScreenArgs>,
    workspace: Option<SpaceSelector>,
    name: &str,
    lines: usize,
) -> Result<i32> {
    let demo = named(ctx, workspace, name).await?;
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
    let demo = named(ctx, workspace, name).await?;
    hosting::send_demo_keys(&demo.launch, keys).await?;
    ctx.emit(&format!("Sent to demo {name}"), Sent { sent: true })?;
    Ok(0)
}

pub(super) fn last_lines(screen: &str, count: usize) -> Option<String> {
    let lines: Vec<&str> = screen.trim_end().lines().collect();
    let start = lines.len().saturating_sub(count);
    let text = lines[start..].join("\n");
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests;
