use anyhow::{Context as _, Result, ensure};

use super::{content::read_body, item_target};
use crate::{
    cli::{
        args::{BodyArgs, changes::PrResolveArgs},
        client,
        context::{CommandContext, Context},
        ui,
    },
    forge::{
        items::{
            action::{Action, ThreadChange},
            link::ItemKind,
            reference::ItemInput,
        },
        numbers::CommentId,
    },
};

pub(super) fn reply(comment: CommentId, body: BodyArgs) -> Result<Action> {
    let reply = read_body(body)?.context("a reply needs --body or --body-file")?;
    Ok(thread(comment, Some(reply), None))
}

pub(super) async fn resolve(
    ctx: &CommandContext<PrResolveArgs>,
    args: PrResolveArgs,
) -> Result<i32> {
    let reply = read_body(args.body)?;
    let ask = reply.is_none() && !args.confirmation.yes;
    let comment = args.comment;
    let action = thread(comment, reply, Some(true));
    let kind = ItemKind::Pr;
    let outcome = "Thread resolved";
    if !ask {
        return super::act(ctx, args.item, kind, action, outcome).await;
    }
    action.validate(kind)?;
    let (target, item) = item_target(ctx, args.item, move |target, item| {
        client::review_thread(target, item, comment)
    })
    .await?;
    confirm_unanswered(ctx, target.clone(), item.clone(), comment).await?;
    super::act_in(ctx, target, item, kind, action, outcome).await
}

pub(super) fn thread(comment: CommentId, reply: Option<String>, resolve: Option<bool>) -> Action {
    Action::Thread(ThreadChange {
        comment,
        reply,
        resolve,
    })
}

/// Ask before resolving a thread without a reply, which leaves the reviewer
/// no reason.
async fn confirm_unanswered(
    ctx: &Context,
    target: crate::protocol::RepoTarget,
    item: Option<ItemInput>,
    comment: CommentId,
) -> Result<()> {
    let read = client::review_thread(target, item, comment).send(&ctx.paths);
    let thread = ctx.progress("Reading thread", read).await?;
    if thread.replies == 0 {
        ensure!(
            ui::confirm(
                ctx,
                &format!("Thread {} has no reply.", thread.first),
                "--body-file with the reason, or --yes"
            )?,
            "thread resolution canceled"
        );
    }
    Ok(())
}
