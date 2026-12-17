use anyhow::{Context as _, Result, ensure};

use super::{content::read_body, item_target};
use crate::{
    cli::{
        args::{BodyArgs, changes::PrResolveArgs},
        client,
        context::{CommandContext, Context},
        ui,
    },
    forge::items::{
        action::{Action, ThreadChange, ThreadTarget},
        link::ItemKind,
        reference::ItemInput,
    },
};

pub(super) fn reply(post: u32, body: BodyArgs) -> Result<Action> {
    let reply = read_body(body)?.context("a reply needs --body or --body-file")?;
    Ok(thread(post, Some(reply), None))
}

pub(super) async fn resolve(
    ctx: &CommandContext<PrResolveArgs>,
    args: PrResolveArgs,
) -> Result<i32> {
    let reply = read_body(args.body)?;
    let ask = reply.is_none() && !args.confirmation.yes;
    let post = args.post;
    let action = thread(post, reply, Some(true));
    let kind = ItemKind::Pr;
    let outcome = "Thread resolved";
    if !ask {
        return super::act(ctx, args.item, kind, action, outcome).await;
    }
    action.validate(kind)?;
    let (target, item) = item_target(ctx, args.item, move |target, item| {
        client::review_thread(target, item, post)
    })
    .await?;
    confirm_unanswered(ctx, target.clone(), item.clone(), post).await?;
    super::act_in(ctx, target, item, kind, action, outcome).await
}

pub(super) fn thread(post: u32, reply: Option<String>, resolve: Option<bool>) -> Action {
    Action::Thread(ThreadChange {
        thread: ThreadTarget::Post(post),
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
    post: u32,
) -> Result<()> {
    let read = client::review_thread(target, item, post).send(&ctx.paths);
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
