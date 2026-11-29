use anyhow::Result;

use crate::cli::{
    args::{
        SpaceFilter,
        resources::{HistoryKind, ResourcesCommand},
    },
    commands::{catalog, leases, simulators},
    context::Context,
};

pub(in crate::cli::commands) async fn run(ctx: Context, command: ResourcesCommand) -> Result<i32> {
    match command {
        ResourcesCommand::Acquire { kind, space } => leases::acquire(ctx, kind, space).await,
        ResourcesCommand::Release { every, kind, space } => {
            leases::release(ctx, every, kind, space).await
        }
        ResourcesCommand::Leases(args) => {
            let ctx = ctx.typed(&args);
            let filter = SpaceFilter {
                space: args.space,
                all: args.all,
            };
            leases::show(&ctx, args.kind, filter).await
        }
        ResourcesCommand::Catalog(args) => {
            catalog::show(&ctx.typed(&args), args.kind, args.workspace).await
        }
        ResourcesCommand::History {
            kind: HistoryKind::Sim(args),
        } => {
            let ctx = ctx.typed(&args);
            let filter = SpaceFilter {
                space: args.workspace,
                all: args.all,
            };
            simulators::history(&ctx, filter, args.limit, args.before).await
        }
    }
}
