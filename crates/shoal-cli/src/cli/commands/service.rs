mod config;
mod daemon;
mod install;

use anyhow::Result;

pub(super) use config::{install_config, packaged_config};
pub(super) use daemon::status as shoal_status;

use crate::cli::{
    args::service::{DaemonCommand, DaemonConnectArgs, DaemonRunArgs},
    context::Context,
    entry::Daemon,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::Text;

impl LeafCommand for DaemonRunArgs {
    const PATH: &'static [&'static str] = &["daemon", "run"];
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for DaemonConnectArgs {
    const PATH: &'static [&'static str] = &["daemon", "connect"];
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

pub(super) async fn run(ctx: Context, command: DaemonCommand, daemon: Daemon) -> Result<i32> {
    match command {
        DaemonCommand::Install(args) => {
            install::install(&ctx.typed(&args), args.dry_run, args.executable).await
        }
        DaemonCommand::Run(args) => {
            let python = crate::cli::python_package::modules;
            let run = daemon.build.run;
            run(
                ctx.paths.into(),
                ctx.env,
                args.managed,
                daemon.handoff,
                python,
            )
            .await?;
            Ok(0)
        }
        DaemonCommand::Start(args) => daemon::start(&ctx.typed(&args)).await,
        DaemonCommand::Stop(args) => daemon::stop(&ctx.typed(&args), args.wait.when()).await,
        DaemonCommand::Restart(args) => daemon::restart(&ctx.typed(&args), args.wait.when()).await,
        DaemonCommand::Slow(args) => super::slow_units::run(&ctx.typed(&args), args).await,
        DaemonCommand::Dump(args) => super::change_log::run(&ctx.typed(&args), args).await,
        DaemonCommand::Connect(_) => super::network::relay(&ctx).await,
    }
}
