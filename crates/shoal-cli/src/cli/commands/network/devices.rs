use anyhow::Result;
use shoal_protocol::devices::ClientDevices;

use crate::{
    cli::{
        args::network::NetworkLsArgs,
        context::CommandContext,
        output::{Palette, Style},
        ui,
    },
    time::UnixTime,
};

/// List the clients that reach Shoal through a gateway, each with its
/// devices.
pub(super) async fn list(ctx: &CommandContext<NetworkLsArgs>) -> Result<i32> {
    let clients = crate::client::devices::list(&ctx.paths).await?;
    ctx.show(clients, |clients| {
        if clients.is_empty() {
            outln!("No client has signed in through a gateway");
        }
        for line in client_lines(clients, Palette::stdout(false), UnixTime::now()) {
            outln!("{line}");
        }
    })?;
    Ok(0)
}

/// Each client's line, who approved it and when, then a row for each of its
/// devices: its name, ID and last use.
fn client_lines(clients: &[ClientDevices], palette: Palette, now: UnixTime) -> Vec<String> {
    let mut lines = Vec::new();
    for listed in clients {
        let client = &listed.client;
        lines.push(format!(
            "{}, approved by {} {}",
            palette.paint(Style::Heading, client.id.as_str()),
            client.approved_by,
            client.approved_at.local_ago(now)
        ));
        let rows = (listed.devices.iter()).map(|device| {
            [
                (format!("  {}", device.name), None),
                (device.id.to_string(), Some(Style::Muted)),
                (format!("used {}", device.last_used.local_ago(now)), None),
            ]
        });
        lines.extend(ui::aligned(rows.collect::<Vec<_>>(), palette));
    }
    lines
}

#[cfg(test)]
mod tests;
