use anyhow::Result;

use crate::cli::{
    args::{
        SpaceFilter,
        resources::{HistoryKind, ResourcesCommand},
        space_arg::ItemSpace,
    },
    commands::{catalog, leases, simulators},
    context::Context,
    ui,
};

pub(in crate::cli::commands) async fn run(ctx: Context, command: ResourcesCommand) -> Result<i32> {
    match command {
        ResourcesCommand::Acquire {
            kind,
            space,
            pr,
            issue,
        } => {
            let space = ui::given_space(&ctx, space, ItemSpace { pr, issue }).await?;
            leases::acquire(ctx, kind, space).await
        }
        ResourcesCommand::Release {
            every,
            kind,
            space,
            pr,
            issue,
        } => {
            let space = ui::given_space(&ctx, space, ItemSpace { pr, issue }).await?;
            leases::release(ctx, every, kind, space).await
        }
        ResourcesCommand::Leases(args) => {
            let ctx = super::super::listing_machine::live(ctx, args.machine.clone())
                .await?
                .typed(&args);
            let filter = SpaceFilter {
                space: ui::given_space(&ctx, args.space, args.by_item).await?,
                all: args.all || args.machine.is_some(),
            };
            leases::show(&ctx, args.kind, filter).await
        }
        ResourcesCommand::Catalog(args) => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            catalog::show(&ctx, args.kind, workspace).await
        }
        ResourcesCommand::History {
            kind: HistoryKind::Sim(args),
        } => {
            let ctx = ctx.typed(&args);
            let filter = SpaceFilter {
                space: ui::given_space(&ctx, args.workspace, args.by_item).await?,
                all: args.all,
            };
            simulators::history(&ctx, filter, args.limit, args.before).await
        }
    }
}
