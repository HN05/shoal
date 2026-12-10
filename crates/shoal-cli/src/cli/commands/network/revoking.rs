use anyhow::Result;
use shoal_protocol::{
    devices::{ClientDevices, Revocation, RevokedDevices},
    hub::{NetworkRevoked, Overview, Revoked},
};

use crate::{
    cli::{
        args::network::NetworkRevokeArgs,
        context::CommandContext,
        leaf::{Effect, LeafCommand},
        output::Style,
        ui,
    },
    time::UnixTime,
};

impl LeafCommand for NetworkRevokeArgs {
    const PATH: &'static [&'static str] = &["network", "revoke"];
    const EFFECT: Effect = Effect::Action;
    type Output = NetworkRevoked;
}

/// Revoke what `args` names: every device with `--all`, else its target,
/// else what the user picks among the machines, or the clients and
/// devices with `--devices`.
pub(super) async fn revoke(
    ctx: &CommandContext<NetworkRevokeArgs>,
    args: NetworkRevokeArgs,
) -> Result<i32> {
    let revoked = match (args.all, args.target) {
        (true, _) => {
            let all = crate::client::devices::revoke(&ctx.paths, Revocation::AllDevices);
            NetworkRevoked::Devices(all.await?)
        }
        (false, Some(target)) => crate::client::hub::revoke(&ctx.paths, target).await?,
        (false, None) => {
            let picked = picked(ctx, args.devices).await?;
            crate::client::hub::revoke(&ctx.paths, picked).await?
        }
    };
    let message = revoked_message(&revoked, UnixTime::now());
    ctx.emit_styled(Style::Success, &message, revoked)?;
    Ok(0)
}

/// What the user picks to revoke: a client or device with `devices`, else
/// a machine, by its ID.
async fn picked(ctx: &CommandContext<NetworkRevokeArgs>, devices: bool) -> Result<String> {
    ui::require_argument(ctx, "what to revoke", "target")?;
    let entries = match devices {
        true => device_entries(&crate::client::devices::list(&ctx.paths).await?),
        false => machine_entries(&crate::client::hub::members(&ctx.paths).await?),
    };
    anyhow::ensure!(!entries.is_empty(), "there is nothing to revoke");
    ui::pick(ctx, "Revoke> ", entries)
}

/// An entry for each joined machine, by its number and name, which picks
/// it by its ID; the hub's own holds no credential.
fn machine_entries(overview: &Overview) -> ui::Entries {
    (overview.members.iter())
        .filter(|member| !member.hub)
        .map(|member| (member.id.to_string(), member.label()))
        .collect()
}

/// An entry for each client, then each of its devices, which picks it by
/// its origin, app ID or device ID.
fn device_entries(clients: &[ClientDevices]) -> ui::Entries {
    let now = UnixTime::now();
    let mut entries = ui::Entries::new();
    for listed in clients {
        let client = &listed.client;
        let count = listed.devices.len();
        let label = format!("client {}, {count} device(s)", client.id);
        entries.push((client.id.to_string(), label));
        for device in &listed.devices {
            let used = device.last_used.local_ago(now);
            let label = format!("  device {} {}, used {used}", device.name, device.id);
            entries.push((device.id.to_string(), label));
        }
    }
    entries
}

fn revoked_message(revoked: &NetworkRevoked, now: UnixTime) -> String {
    match revoked {
        NetworkRevoked::Machine(revoked) => machine_message(revoked, now),
        NetworkRevoked::Devices(revoked) => devices_message(revoked),
    }
}

/// The machine may still hold the values it fetched of settings from other
/// machines, so the report names them.
fn machine_message(revoked: &Revoked, now: UnixTime) -> String {
    let member = &revoked.member;
    let mut message = format!(
        "Revoked the credential of machine {} ({})",
        member.label(),
        member.id
    );
    if !revoked.fetched.is_empty() {
        message.push_str(&format!(
            "\n{} may still hold these values it fetched; rotate them:",
            member.name
        ));
    }
    for fetched in &revoked.fetched {
        message.push_str(&format!(
            "\n  {} from {}, last {}",
            fetched.setting,
            fetched.machine,
            fetched.last_at.local_ago(now)
        ));
    }
    message
}

/// The client revoked, if any, then each device that went with it.
fn devices_message(revoked: &RevokedDevices) -> String {
    let mut message = match &revoked.client {
        Some(client) => format!(
            "Revoked client {}; its next sign-in asks for approval again",
            client.id
        ),
        None if revoked.devices.is_empty() => "No device to revoke".to_owned(),
        None => "Revoked".to_owned(),
    };
    for device in &revoked.devices {
        message.push_str(&format!("\n  device {} ({})", device.name, device.id));
    }
    message
}

#[cfg(test)]
mod tests;
