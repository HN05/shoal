use crate::cli::{
    args::internal::{ImportMovedArgs, PlaceSessionsArgs},
    context::Context,
};
use anyhow::Result;
use shoal_protocol::transfer::Claim;

pub(super) async fn import(ctx: Context, args: ImportMovedArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    let claim = match (args.ticket, args.takeover) {
        (Some(ticket), _) => Claim::Move(ticket),
        (None, true) => Claim::Takeover,
        (None, false) => Claim::Plain,
    };
    shoal_workers::arrivals::import_moved(ctx.caller(), &ctx, claim, !args.no_resume).await
}

pub(super) async fn place_sessions(ctx: Context, args: PlaceSessionsArgs) -> Result<i32> {
    if args.restored {
        shoal_workers::reopening::place_sessions(ctx.caller()).await
    } else {
        shoal_workers::launch::place_forked_sessions(ctx.caller(), args.repository).await
    }
}
