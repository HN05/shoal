use anyhow::Result;
use shoal_protocol::space_names::SpaceSelector;

use crate::cli::{
    args::sessions::DemoSendArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
    ui::{self, Acting, Fallback},
};
use crate::client::{demos, output::demo::Sent};

impl LeafCommand for DemoSendArgs {
    const PATH: &'static [&'static str] = &["demo", "send"];
    const EFFECT: Effect = Effect::Action;
    type Output = Sent;
}

pub(super) async fn send(
    ctx: &CommandContext<DemoSendArgs>,
    workspace: Option<SpaceSelector>,
    name: String,
    keys: String,
) -> Result<i32> {
    let acting = sending(&name, &keys);
    let id = ui::select_workspace(ctx, workspace, Fallback::Picker(&acting)).await?;
    let message = format!("Sent to demo {name}");
    demos::send_keys(id, name, keys).send(&ctx.paths).await?;
    ctx.emit(&message, Sent { sent: true })?;
    Ok(0)
}

pub(super) fn sending(name: &str, keys: &str) -> Acting {
    let (name, keys) = (name.to_owned(), keys.to_owned());
    Acting::request(move |workspace| demos::send_keys(workspace, name.clone(), keys.clone()))
}
