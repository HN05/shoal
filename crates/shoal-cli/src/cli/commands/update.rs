//! `shoal update`.
use anyhow::Result;
use shoal_protocol::hub::{HubUpdate, Updating};

use crate::{
    cli::{
        args::service::UpdateArgs, commands::network, context::CommandContext, leaf::LeafCommand,
        output::Style,
    },
    client::output::update::{Executable, Update},
    update::{Installed, RELEASES, Release, Target, platform},
};

impl LeafCommand for UpdateArgs {
    const PATH: &'static [&'static str] = &["update"];
    type Output = Update;
}

pub(super) async fn run(ctx: &CommandContext<UpdateArgs>, version: Option<String>) -> Result<i32> {
    let asked = crate::client::hub::update(&ctx.paths, version.clone());
    match ctx.progress("Updating Shoal", asked).await? {
        Some(Updating::Hub(updated)) => report_hub(ctx, updated),
        Some(Updating::Here {
            version,
            hub_release,
        }) => install_here(ctx, Target::of(version), hub_release).await,
        // No daemon of this release answers whether this machine joined a
        // hub.
        None => install_here(ctx, Target::of(version), None).await,
    }
}

/// Report the rollout the hub recorded.
fn report_hub(ctx: &CommandContext<UpdateArgs>, updated: HubUpdate) -> Result<i32> {
    let message = hub_update_message(&updated);
    ctx.emit_styled(Style::Success, &message, Update::Hub(updated))?;
    Ok(0)
}

/// What `shoal update` says of the rollout `updated` names: where it
/// stands, then each machine's stage.
fn hub_update_message(updated: &HubUpdate) -> String {
    let Some(rollout) = &updated.rollout else {
        return format!("The hub's Shoal {} is up to date", updated.running);
    };
    let mut lines = vec![network::rollout_line(rollout, &updated.running)];
    lines.extend(network::machine_lines(rollout));
    if !updated.restarts {
        lines.push(
            "The hub's daemon runs in the foreground: restart it there once it switches".into(),
        );
    }
    lines.join("\n")
}

/// Replace this machine's downloaded installation with the `wanted`
/// release, while its hub, if it refuses this machine, runs `hub_release`.
async fn install_here(
    ctx: &CommandContext<UpdateArgs>,
    wanted: Target,
    hub_release: Option<String>,
) -> Result<i32> {
    let installation = Installed::current()?.downloaded()?;
    let target = installation.path().to_owned();
    let current = env!("CARGO_PKG_VERSION");
    let suffix = installation.asset_suffix(&platform()?);
    let http = ctx.http.get()?;
    let release = ctx
        .progress(
            "Checking for the release",
            Release::find(http, RELEASES, &wanted, &suffix),
        )
        .await?;
    if !wanted.replaces(release.version(), current)? {
        let message = format!(
            "Shoal {current} is up to date{}",
            hub_refusal(hub_release.as_deref(), current)
        );
        ctx.emit(
            &message,
            Update::ThisMachine(Executable {
                updated: false,
                previous: None,
                version: current.to_owned(),
                latest: Some(release.version().to_owned()),
                path: target,
                hub_release,
            }),
        )?;
        return Ok(0);
    }
    let staged = ctx
        .progress(
            &format!("Installing Shoal {}", release.version()),
            release.stage(http, &installation),
        )
        .await?;
    staged.install()?;
    ctx.emit(
        &format!(
            "Updated Shoal {current} to {} at {}\nA managed daemon restarts with it once idle; run `shoal daemon restart` to apply it now.{}",
            release.version(),
            target.display(),
            hub_refusal(hub_release.as_deref(), release.version())
        ),
        Update::ThisMachine(Executable {
            updated: true,
            previous: Some(current.to_owned()),
            version: release.version().to_owned(),
            latest: None,
            path: target,
            hub_release,
        }),
    )?;
    Ok(0)
}

/// The line that says the hub, which runs `hub_release`, still refuses this
/// machine at `version`; empty when it does not.
fn hub_refusal(hub_release: Option<&str>, version: &str) -> String {
    match hub_release {
        Some(hub) if hub != version => format!(
            "\nThe hub runs Shoal {hub} and refuses this machine until it runs that release."
        ),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests;
