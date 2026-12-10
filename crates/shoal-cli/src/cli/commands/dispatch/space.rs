use anyhow::Result;

use crate::cli::{
    args::space::SpaceCommand,
    commands::{inbox, listing, log, spaces},
    context::Context,
};
use shoal_protocol::model::HiddenSpaces;

pub(in crate::cli::commands) async fn run(ctx: Context, command: SpaceCommand) -> Result<i32> {
    match command {
        SpaceCommand::Open(args) => {
            let space = args.by_item.or(args.space)?;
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
            spaces::list(&ctx, &filter, args.machine.as_ref(), args.chats, hidden).await
        }
        SpaceCommand::Status(args) => {
            spaces::status(&ctx.typed(&args), args.space, args.item, &args.page).await
        }
        SpaceCommand::Log(args) => log::run(&ctx.typed(&args), args).await,
        SpaceCommand::Reparent(args) => spaces::reparent(&ctx.typed(&args), args).await,
        SpaceCommand::Read(args) => {
            let ctx = ctx.typed(&args);
            spaces::read(&ctx, spaces::Reading::Read, args).await
        }
        SpaceCommand::Unread(args) => {
            let ctx = ctx.typed(&args);
            spaces::read(&ctx, spaces::Reading::Unread, args.reading).await
        }
        SpaceCommand::Rename(args) => {
            let ctx = ctx.typed(&args);
            match spaces::asked(args)? {
                spaces::Asked::Rename { space, name } => spaces::rename(&ctx, space, name).await,
                spaces::Asked::Pick(space) => spaces::rename_picked(&ctx, space).await,
                spaces::Asked::Request(space) => spaces::request_name(&ctx, space).await,
            }
        }
    }
}
