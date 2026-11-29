use anyhow::Result;

use crate::cli::{
    args::approvals::{ApprovalsArgs, ApprovalsCommand},
    commands::approvals,
    context::Context,
};

pub(in crate::cli::commands) async fn run(
    ctx: Context,
    command: Option<ApprovalsCommand>,
    args: ApprovalsArgs,
) -> Result<i32> {
    match command {
        Some(ApprovalsCommand::Withdraw(args)) => {
            approvals::withdraw(&ctx.typed(&args), args.number).await
        }
        None => approvals::run(&ctx.typed(&args), args).await,
    }
}
