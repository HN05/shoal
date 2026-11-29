//! `shoal hub update`.
use anyhow::Result;

use crate::cli::{
    args::hub::HubUpdateArgs, context::CommandContext, leaf::LeafCommand, output::Style,
};

impl LeafCommand for HubUpdateArgs {
    const PATH: &'static [&'static str] = &["hub", "update"];
    type Output = shoal_protocol::hub::HubUpdate;
}

pub(super) async fn update(ctx: &CommandContext<HubUpdateArgs>) -> Result<i32> {
    let updated = ctx
        .progress("Updating the hub", crate::client::hub::update(&ctx.paths))
        .await?;
    let message = match &updated.installed {
        Some(version) if updated.restarts => format!(
            "Updated the hub from Shoal {} to {version}; its daemon restarts on it once idle, and the machines that follow it install it too",
            updated.previous
        ),
        Some(version) => format!(
            "Updated the hub from Shoal {} to {version}; its daemon runs in the foreground, so restart it there, and the machines that follow it then install it too",
            updated.previous
        ),
        None => format!("The hub's Shoal {} is up to date", updated.previous),
    };
    ctx.emit_styled(Style::Success, &message, updated)?;
    Ok(0)
}
