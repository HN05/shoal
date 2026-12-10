mod forward;
mod list;
mod lookup;
mod open;
mod presets;
mod screen;
mod start;
mod stop;

use anyhow::{Result, ensure};

use crate::cli::{
    args::sessions::{
        DemoArgs, DemoCommand, DemoScreenArgs, DemoSendArgs, DemoStartArgs, DemoStopArgs,
    },
    context::Context,
    leaf::{Effect, LeafCommand},
    ui::{self, Acting},
};
use crate::client::output::demo::Forwarding;
use shoal_protocol::demos::DemoUse;

/// Opening a demo of another machine forwards it here; one of this machine
/// opens in its place.
impl LeafCommand for DemoArgs {
    const PATH: &'static [&'static str] = &["demo"];
    const EFFECT: Effect = Effect::Read;
    type Output = Forwarding;
}

pub(super) async fn run(ctx: Context, mut args: DemoArgs) -> Result<i32> {
    // Without its token, the daemon would answer a workspace process as the user.
    ensure!(
        ctx.paths.is_scoped() || !ctx.inherits_scope(),
        "a workspace process that cleared its scope token cannot use shoal demo"
    );
    // Before a picker opens or anything is stopped or replaced.
    if let Some(name) = requested_name(args.command.as_ref(), args.name.as_deref()) {
        shoal_protocol::demos::validate_name(name)?;
    }
    match args.command.take() {
        None => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            open::open(&ctx, args.name, workspace).await
        }
        Some(DemoCommand::Start(args)) => {
            let ctx = ctx.typed(&args);
            let workspace = args.by_item.or(args.workspace)?;
            let overrides = shoal_protocol::demos::Overrides {
                preset: args.preset,
                scheme: args.scheme,
                open: args.open,
                ports: args.ports,
            };
            (start::start(
                &ctx,
                workspace,
                args.name,
                overrides,
                args.queue,
                args.command,
                args.launch,
            ))
            .await
        }
        Some(DemoCommand::Stop(args)) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            stop::stop(&ctx, workspace, args.name).await
        }
        Some(DemoCommand::Ls(args)) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            list::list(&ctx, workspace).await
        }
        Some(DemoCommand::Screen(args)) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            screen::screen(&ctx, workspace, &args.name, args.lines).await
        }
        Some(DemoCommand::Send(args)) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            screen::send(&ctx, workspace, &args.name, &args.keys).await
        }
    }
}

/// Opening and listing demos pick no workspace.
pub(super) fn acting(command: Option<&DemoCommand>) -> Option<Acting> {
    match command {
        Some(DemoCommand::Start(_)) => Some(start::starting()),
        Some(DemoCommand::Stop(_)) => Some(stop::stopping()),
        Some(DemoCommand::Screen(_)) => Some(lookup::looking(DemoUse::Watch)),
        Some(DemoCommand::Send(_)) => Some(lookup::looking(DemoUse::Operate)),
        Some(DemoCommand::Ls(_)) | None => None,
    }
}

fn requested_name<'a>(command: Option<&'a DemoCommand>, name: Option<&'a str>) -> Option<&'a str> {
    match command {
        None => name,
        Some(
            DemoCommand::Start(DemoStartArgs { name, .. })
            | DemoCommand::Stop(DemoStopArgs { name, .. }),
        ) => name.as_deref(),
        Some(
            DemoCommand::Screen(DemoScreenArgs { name, .. })
            | DemoCommand::Send(DemoSendArgs { name, .. }),
        ) => Some(name),
        Some(DemoCommand::Ls(_)) => None,
    }
}
