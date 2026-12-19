mod forward;
mod list;
mod lookup;
mod open;
mod presets;
mod screen;
mod send;
mod start;
mod stop;

use anyhow::{Result, ensure};

use crate::cli::{
    args::sessions::{
        DemoCommand, DemoHelpArgs, DemoOpenArgs, DemoScreenArgs, DemoSendArgs, DemoStartArgs,
        DemoStopArgs,
    },
    context::Context,
    leaf::{Effect, LeafCommand},
    ui::{self, Acting},
};
use crate::client::output::Text;

/// Bare `shoal demo` prints the group's help.
impl LeafCommand for DemoHelpArgs {
    const PATH: &'static [&'static str] = &["demo"];
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

pub(super) async fn run(ctx: Context, command: DemoCommand) -> Result<i32> {
    // Without its token, the daemon would answer a workspace process as the user.
    ensure!(
        ctx.paths.is_scoped() || !ctx.inherits_scope(),
        "a workspace process that cleared its scope token cannot use shoal demo"
    );
    // Before a picker opens or anything is stopped or replaced.
    if let Some(name) = requested_name(&command) {
        shoal_protocol::demos::validate_name(name)?;
    }
    match command {
        DemoCommand::Start(args) => {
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
        DemoCommand::Open(args) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            open::open(&ctx, args.name, workspace).await
        }
        DemoCommand::Stop(args) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            stop::stop(&ctx, workspace, args.name).await
        }
        DemoCommand::Ls(args) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            list::list(&ctx, workspace).await
        }
        DemoCommand::Screen(args) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            screen::screen(&ctx, workspace, args.name, args.lines).await
        }
        DemoCommand::Send(args) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            send::send(&ctx, workspace, args.name, args.keys).await
        }
    }
}

/// Opening and listing demos pick no workspace.
pub(super) fn acting(command: &DemoCommand) -> Option<Acting> {
    match command {
        DemoCommand::Start(_) => Some(start::starting()),
        DemoCommand::Stop(_) => Some(stop::stopping()),
        DemoCommand::Screen(args) => Some(screen::reading(&args.name, args.lines)),
        DemoCommand::Send(args) => Some(send::sending(&args.name, &args.keys)),
        DemoCommand::Open(_) | DemoCommand::Ls(_) => None,
    }
}

fn requested_name(command: &DemoCommand) -> Option<&str> {
    match command {
        DemoCommand::Start(DemoStartArgs { name, .. })
        | DemoCommand::Open(DemoOpenArgs { name, .. })
        | DemoCommand::Stop(DemoStopArgs { name, .. }) => name.as_deref(),
        DemoCommand::Screen(DemoScreenArgs { name, .. })
        | DemoCommand::Send(DemoSendArgs { name, .. }) => Some(name),
        DemoCommand::Ls(_) => None,
    }
}
