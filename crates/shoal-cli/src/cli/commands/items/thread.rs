use anyhow::{Context as _, Result, ensure};

use super::{content::read_body, item_target};
use crate::{
    cli::{
        args::{BodyArgs, changes::ItemSelector},
        client,
        context::{CommandContext, Context},
        leaf::Prints,
        ui,
    },
    forge::items::{
        action::{Action, ThreadChange, ThreadTarget},
        item::Item,
        link::ItemKind,
        reference::ItemInput,
    },
};

pub(in crate::cli::commands) fn reply(post: u32, body: BodyArgs) -> Result<Action> {
    let reply = read_body(body)?.context("a reply needs --body or --body-file")?;
    Ok(thread(post, Some(reply), None))
}

/// Resolve the review thread of the post `post` of the PR `selector`
/// names, or unresolve it, asking first where nobody replied unless `yes`.
pub(in crate::cli::commands) async fn resolve<C: Prints<Item>>(
    ctx: &CommandContext<C>,
    selector: ItemSelector,
    post: u32,
    resolved: bool,
    yes: bool,
) -> Result<i32> {
    let action = thread(post, None, Some(resolved));
    let kind = ItemKind::Pr;
    let outcome = match resolved {
        true => "Thread resolved",
        false => "Thread unresolved",
    };
    if !resolved || yes {
        return super::act(ctx, selector, kind, action, outcome).await;
    }
    action.validate(kind)?;
    let (target, item) = item_target(ctx, selector, move |target, item| {
        client::review_thread(target, item, post)
    })
    .await?;
    confirm_unanswered(ctx, target.clone(), item.clone(), post).await?;
    super::act_in(ctx, target, item, kind, action, outcome).await
}

fn thread(post: u32, reply: Option<String>, resolve: Option<bool>) -> Action {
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
                &format!("The thread of post{post} has no reply."),
                "a reply with shoal send, or --yes"
            )?,
            "thread resolution canceled"
        );
    }
    Ok(())
}
