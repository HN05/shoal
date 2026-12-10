use anyhow::Result;

use crate::cli::{
    args::service::{ConfigCommand, ServiceCommand},
    commands::{config_setup, configuration, network, service, update},
    context::Context,
    entry::Daemon,
    ui,
};

pub(in crate::cli::commands) async fn run(
    ctx: Context,
    command: ServiceCommand,
    daemon: Daemon,
) -> Result<i32> {
    match command {
        ServiceCommand::Config { command } => match command {
            ConfigCommand::Set(args) => {
                let ctx = ctx.typed(&args);
                let file = configuration::EditedFile::new(args.repository, args.shared);
                let changes = configuration::sets(args.assignments)?;
                configuration::edit(&ctx, changes, file).await
            }
            ConfigCommand::Unset(args) => {
                let ctx = ctx.typed(&args);
                let file = configuration::EditedFile::new(args.repository, args.shared);
                configuration::edit(&ctx, configuration::unsets(args.keys), file).await
            }
            ConfigCommand::Show(args) => {
                let ctx = ctx.typed(&args);
                let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
                configuration::show(&ctx, workspace, args.repository).await
            }
            ConfigCommand::Check(args) => {
                let ctx = ctx.typed(&args);
                configuration::check(&ctx, args.file, args.repository).await
            }
            ConfigCommand::Reference(args) => configuration::reference(&ctx.typed(&args)),
            ConfigCommand::Reload(args) => configuration::reload(&ctx.typed(&args)).await,
            ConfigCommand::Reset(args) => service::install_config(&ctx.typed(&args), None).await,
            ConfigCommand::Install(args) => {
                let ctx = ctx.typed(&args);
                let name = service::packaged_config(&ctx, args.name)?;
                service::install_config(&ctx, Some(name)).await
            }
            ConfigCommand::Setup(args) => config_setup::start(&ctx.typed(&*args), *args).await,
        },
        ServiceCommand::Update(args) => update::run(&ctx.typed(&args), args.version).await,
        ServiceCommand::Daemon { command } => service::run(ctx, command, daemon).await,
        ServiceCommand::Network { command } => network::run(ctx, command).await,
    }
}
