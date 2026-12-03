use anyhow::Result;

use crate::cli::{
    args::space::{RenameArgs, SpaceCommand},
    commands::{inbox, listing, log, spaces},
    context::Context,
};
use shoal_protocol::{model::HiddenSpaces, space_names::SpaceSelector};

pub(in crate::cli::commands) async fn run(ctx: Context, command: SpaceCommand) -> Result<i32> {
    match command {
        SpaceCommand::Open(args) => spaces::open(&ctx, args.space, args.app, args.args).await,
        SpaceCommand::Inbox(args) => {
            let ctx = ctx.typed(&args);
            let filter = listing::ListFilter::resolve(&ctx, args.repository, vec![]).await?;
            inbox::list(&ctx, &filter).await
        }
        SpaceCommand::List(args) => {
            let ctx = ctx.typed(&args);
            let filter = listing::ListFilter::resolve(&ctx, args.repository, args.status).await?;
            let hidden = HiddenSpaces::shown_if(args.hidden);
            spaces::list(&ctx, &filter, args.chats, hidden).await
        }
        SpaceCommand::Status(args) => {
            spaces::status(&ctx.typed(&args), args.space, args.item).await
        }
        SpaceCommand::Log(args) => log::run(&ctx.typed(&args), args).await,
        SpaceCommand::Rename(args) => {
            let ctx = ctx.typed(&args);
            match args {
                RenameArgs {
                    space,
                    name: Some(name),
                    request: false,
                } => spaces::rename(&ctx, space, name).await,
                RenameArgs {
                    space: None,
                    name: None,
                    request: false,
                } => spaces::rename_picked(&ctx).await,
                // Otherwise only --request leaves out the name, and its single
                // argument takes the name's place.
                RenameArgs { space, name, .. } => {
                    let named = name.map(|name| SpaceSelector::parse(&name)).transpose()?;
                    spaces::request_name(&ctx, named.or(space)).await
                }
            }
        }
    }
}
