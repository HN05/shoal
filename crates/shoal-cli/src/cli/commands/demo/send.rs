use anyhow::Result;
use shoal_protocol::{
    demos::{DemoUse, Running},
    space_names::SpaceSelector,
};
use shoal_workers::hosting;

use super::lookup::{find, running};
use crate::cli::{
    args::sessions::DemoSendArgs,
    context::{CommandContext, Context},
    leaf::{Effect, LeafCommand},
    ui::{self, Acting, Fallback},
};
use crate::client::output::demo::Sent;

impl LeafCommand for DemoSendArgs {
    const PATH: &'static [&'static str] = &["demo", "send"];
    const EFFECT: Effect = Effect::Action;
    type Output = Sent;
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

async fn named(ctx: &Context, workspace: Option<SpaceSelector>, name: &str) -> Result<Running> {
    let acting = sending();
    let id = ui::select_workspace(ctx, workspace, Fallback::Picker(&acting)).await?;
    let workspace = crate::client::workspaces::inspect(id)
        .send(&ctx.paths)
        .await?
        .workspace;
    find(
        running(ctx, Some(&workspace), DemoUse::Operate).await?,
        name,
        Some(&workspace),
    )
}

pub(super) fn sending() -> Acting {
    Acting::here(|workspace| crate::client::demos::listed(workspace, DemoUse::Operate))
}
