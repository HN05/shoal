use anyhow::{Context as _, Result, bail, ensure};
use shoal_protocol::threads::ThreadNumber;

use super::{item_selector, named};
use crate::cli::{
    args::{
        BodyArgs,
        changes::AttachArgs,
        conversations::{AmendArgs, ConversationArg},
        items::NamedItem,
        space_arg::SpaceArg,
    },
    commands::items::content,
    context::Context,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::conversations::Conversed;

impl LeafCommand for AmendArgs {
    const PATH: &'static [&'static str] = &["amend"];
    const EFFECT: Effect = Effect::Action;
    type Output = Conversed;
}

/// Replace the text of a thread's post, or the body of an issue's or
/// PR's comment, that the caller wrote.
pub(in crate::cli::commands) async fn amend(ctx: Context, args: AmendArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    let AmendArgs {
        post,
        text,
        body_file,
        files,
        space,
    } = args;
    let body = BodyArgs {
        body: text,
        body_file,
    };
    match amendment(post, space, body, &files)? {
        Amendment::ThreadPost { thread, post, body } => {
            let text = content::read_body(body)?.context("give the post's new text")?;
            crate::cli::commands::threads::amend(&ctx, thread, post, text).await
        }
        Amendment::ItemPost {
            item,
            space,
            post,
            body,
        } => {
            let kind = item
                .kind
                .item()
                .context("only an issue or PR has comments")?;
            let action = content::comment_edit(body, files, post)?;
            let amended = format!("Amended {}/post{post}", named(&item));
            let selector = item_selector(&ctx, &item, space).await?;
            crate::cli::commands::items::act(&ctx, selector, kind, action, &amended).await
        }
    }
}

/// What `shoal amend` replaces.
#[derive(Debug)]
enum Amendment {
    ThreadPost {
        thread: ThreadNumber,
        post: u32,
        body: BodyArgs,
    },
    /// The comment's text and the body file whose directory its image
    /// references are relative to.
    ItemPost {
        item: NamedItem,
        space: Option<SpaceArg>,
        post: u32,
        body: BodyArgs,
    },
}

/// The amendment `shoal amend` asks of `post`, refused where it names no
/// post or where its arguments fit the other kind of post.
fn amendment(
    post: ConversationArg,
    space: Option<SpaceArg>,
    body: BodyArgs,
    files: &AttachArgs,
) -> Result<Amendment> {
    match post {
        ConversationArg::ThreadPost { thread, post } => {
            ensure!(
                space.is_none(),
                "a thread's selector names its space, such as s3/t2/post{post}"
            );
            ensure!(
                files.attach.is_empty(),
                "a thread's post keeps its files; attach more in a new post with shoal send {thread}"
            );
            ensure!(
                body.body.is_some() || body.body_file.is_some(),
                "give the post's new text, or --body-file"
            );
            Ok(Amendment::ThreadPost { thread, post, body })
        }
        ConversationArg::ItemPost { item, post } => Ok(Amendment::ItemPost {
            item,
            space,
            post,
            body,
        }),
        ConversationArg::Thread(thread) => {
            bail!("name the post of {thread} to amend, such as {thread}/post2")
        }
        ConversationArg::Item(item) => bail!(
            "name the comment of {} to amend, such as {}/post2; shoal {} edit --body changes its description",
            named(&item),
            named(&item),
            item.kind
        ),
    }
}

#[cfg(test)]
mod tests;
