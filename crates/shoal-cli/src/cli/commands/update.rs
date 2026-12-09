//! `shoal update`.
use anyhow::Result;
use shoal_protocol::hub::{HubUpdate, Updating};

use crate::{
    cli::{args::service::UpdateArgs, context::CommandContext, leaf::LeafCommand, output::Style},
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
        Some(Updating::Here { version }) => install_here(ctx, Target::of(version)).await,
        // No daemon runs to say whether this machine joined a hub.
        None => install_here(ctx, Target::of(version)).await,
    }
}

/// Report what the hub this machine joined installed.
fn report_hub(ctx: &CommandContext<UpdateArgs>, updated: HubUpdate) -> Result<i32> {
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
    ctx.emit_styled(Style::Success, &message, Update::Hub(updated))?;
    Ok(0)
}

/// Replace this machine's downloaded installation with the `wanted`
/// release.
async fn install_here(ctx: &CommandContext<UpdateArgs>, wanted: Target) -> Result<i32> {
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
        ctx.emit(
            &format!("Shoal {current} is up to date"),
            Update::ThisMachine(Executable {
                updated: false,
                previous: None,
                version: current.to_owned(),
                latest: Some(release.version().to_owned()),
                path: target,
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
            "Updated Shoal {current} to {} at {}\nA managed daemon restarts with it once idle; run `shoal daemon restart` to apply it now.",
            release.version(),
            target.display()
        ),
        Update::ThisMachine(Executable {
            updated: true,
            previous: Some(current.to_owned()),
            version: release.version().to_owned(),
            latest: None,
            path: target,
        }),
    )?;
    Ok(0)
}
