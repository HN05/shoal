mod configuration;
mod elsewhere;
mod listing;
mod moving;
mod naming;
mod registration;
mod removal;
mod selection;
mod sharing;
mod sync;

pub(super) use configuration::local_config_path;
pub(super) use registration::{offer_registration, offer_unregistered};
pub(super) use selection::{REPOSITORY, absolute, chosen};

use anyhow::Result;

use crate::cli::{args::repository::RepoCommand, context::Context};

pub(super) async fn run(ctx: Context, command: RepoCommand) -> Result<i32> {
    match command {
        RepoCommand::Labels(args) => {
            super::labels::labels(&ctx.typed(&args), args.repository).await
        }
        RepoCommand::Sync(args) => sync::sync(&ctx.typed(&args), args.repository).await,
        RepoCommand::Config(args) => configuration::show(&ctx.typed(&args), args.repository).await,
        RepoCommand::Add(args) => {
            let ctx = ctx.typed(&args);
            registration::add(&ctx, args.source, args.name, args.path, args.shared).await
        }
        RepoCommand::Ls(args) => listing::list(&ctx.typed(&args)).await,
        RepoCommand::Rename(args) => {
            naming::rename(&ctx.typed(&args), args.repository, args.name).await
        }
        RepoCommand::Share(args) => sharing::share(&ctx.typed(&args), args.repository, true).await,
        RepoCommand::Unshare(args) => {
            sharing::share(&ctx.typed(&args), args.repository, false).await
        }
        RepoCommand::Setup(args) => {
            let ctx = ctx.typed(&args);
            let options = super::repo_setup::Options {
                here: args.here,
                agent: args.agent,
                model: args.model.into(),
                args: args.args,
            };
            super::repo_setup::start(&ctx, args.repository, options).await
        }
        RepoCommand::Rm(args) => {
            let ctx = ctx.typed(&args);
            let machines = removal::Machines::of(args.machine, args.all);
            let options = removal::Options {
                force: args.force,
                confirmed: args.confirmation.yes,
            };
            removal::remove(&ctx, args.repository, machines, options).await
        }
        RepoCommand::Move(args) => {
            moving::run(&ctx.typed(&args), args).await?;
            Ok(0)
        }
    }
}
