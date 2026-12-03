use anyhow::Result;

use crate::cli::{
    args::{
        space::{RenameArgs, SpaceCommand},
        space_arg::SpaceArg,
    },
    commands::{inbox, listing, log, spaces},
    context::Context,
    ui,
};
use shoal_protocol::model::HiddenSpaces;

pub(in crate::cli::commands) async fn run(ctx: Context, command: SpaceCommand) -> Result<i32> {
    match command {
        SpaceCommand::Open(args) => {
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            spaces::open(&ctx, space, args.app, args.args).await
        }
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
            let RenameArgs {
                space,
                by_item,
                name,
                request,
            } = args;
            match (by_item.or(space)?, name, request) {
                (space, Some(name), false) => {
                    let space = ui::maybe_space_of(&ctx, space).await?;
                    spaces::rename(&ctx, space, name).await
                }
                (None, None, false) => spaces::rename_picked(&ctx).await,
                // Otherwise only --request leaves out the name, and its single
                // argument takes the name's place.
                (space, name, _) => {
                    let named = name.map(|name| SpaceArg::parse(&name)).transpose()?;
                    let space = ui::maybe_space_of(&ctx, named.or(space)).await?;
                    spaces::request_name(&ctx, space).await
                }
            }
        }
    }
}
