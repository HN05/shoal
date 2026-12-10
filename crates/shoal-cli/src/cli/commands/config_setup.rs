use crate::cli::context::CommandContext;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use super::start;
use crate::{
    cli::{args::service::ConfigSetupArgs, context::Context, ui},
    config::{Config, modes},
};
use shoal_protocol::launches::{Launch, Setup};
use shoal_protocol::space_names::SpaceName;

/// The packaged default config is written first when there is none, and the
/// daemon settles the agent as it settles every start's. The chat starts at
/// once, focused beside this terminal unless `--here`, since the user works
/// with it straight away.
impl crate::cli::leaf::LeafCommand for ConfigSetupArgs {
    const PATH: &'static [&'static str] = &["config", "setup"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = crate::client::output::starts::Started;
}

pub(super) async fn start(
    ctx: &CommandContext<ConfigSetupArgs>,
    mut args: ConfigSetupArgs,
) -> Result<i32> {
    let config = installed_config(ctx)?;
    let launch = Launch {
        setup: Some(Setup::Config),
        name: Some(SpaceName::derive(modes::ModeName::SETUP.as_str(), "chat")),
        agent: args.agent.take(),
        model: std::mem::take(&mut args.model).into(),
        prompt: Some(subject(&config)),
        task: start::launch_args(args.args)?,
        directory: ui::current_directory()?,
        env: Some(crate::terminal::start_environment(&ctx.env)),
        ..Launch::default()
    };
    let options = start::StartOptions {
        here: args.here,
        focus: !start::leaves_caller(ctx, args.here),
        ..Default::default()
    };
    start::settle_new(ctx, launch, &options).await
}

/// The global config file, in a directory that exists and is named as the
/// agent's working directories name it; the packaged default is written
/// first when the file does not exist, as `config install default` writes
/// it.
fn installed_config(ctx: &Context) -> Result<PathBuf> {
    let (path, created) = Config::install(&ctx.paths)?;
    if created {
        eprintln!("Installed config default at {}", path.display());
    }
    let directory = crate::agents::writable_config_dir(&path)?;
    Ok(directory.join(path.file_name().context("the config has no file name")?))
}

fn subject(config: &Path) -> String {
    let config = config.display();
    format!(
        "Set up Shoal's global config, `{config}`, for this machine. Write only that \
         file, never a repository's config.\n\n\
         Edit `{config}` in place and keep its comments: `shoal config set` is not \
         available to you. After `shoal config reload`, tell the user if the daemon \
         rejected the file."
    )
}

#[cfg(test)]
mod tests;
