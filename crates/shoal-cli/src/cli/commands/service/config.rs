use anyhow::Result;

use crate::cli::{
    args::service::{ConfigInstallArgs, ConfigResetArgs},
    commands::configuration,
    context::{CommandContext, Context},
    leaf::{Effect, LeafCommand, Prints},
    ui,
};
use crate::client::output::daemon::ConfigInstalled;

impl LeafCommand for ConfigInstallArgs {
    const PATH: &'static [&'static str] = &["config", "install"];
    const EFFECT: Effect = Effect::Action;
    type Output = ConfigInstalled;
}

impl LeafCommand for ConfigResetArgs {
    const PATH: &'static [&'static str] = &["config", "reset"];
    const EFFECT: Effect = Effect::Action;
    type Output = ConfigInstalled;
}

pub(in crate::cli::commands) fn packaged_config(
    ctx: &Context,
    name: Option<String>,
) -> Result<String> {
    match name {
        Some(name) => Ok(name),
        None => {
            ui::require_argument(ctx, "packaged config", "name")?;
            ui::pick(
                ctx,
                "Config> ",
                crate::config::PACKAGED
                    .iter()
                    .map(|(name, _)| ((*name).to_owned(), (*name).to_owned()))
                    .collect(),
            )
        }
    }
}

pub(in crate::cli::commands) async fn install_config<C: Prints<ConfigInstalled>>(
    ctx: &CommandContext<C>,
    name: Option<String>,
) -> Result<i32> {
    let (name, (config, backup)) = match name {
        None => (
            "default".to_owned(),
            crate::config::Config::reset(&ctx.paths)?,
        ),
        Some(name) => {
            let installed = crate::config::Config::install_named(&ctx.paths, &name)?;
            (name, installed)
        }
    };
    let message = match &backup {
        Some(backup) => format!(
            "Moved your config to {}\nInstalled config {name} at {}",
            backup.display(),
            config.display()
        ),
        None => format!("Installed config {name} at {}", config.display()),
    };
    let reloaded = configuration::reload_daemon(ctx).await;
    ctx.emit(
        &configuration::reload_message(message, reloaded),
        ConfigInstalled {
            name: name.to_owned(),
            config,
            backup,
            daemon_reloaded: reloaded,
        },
    )?;
    Ok(0)
}
