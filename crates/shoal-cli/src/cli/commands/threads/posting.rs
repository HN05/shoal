use crate::cli::{context::CommandContext, leaf::Prints};
use shoal_protocol::chat_marks::ChatMarked;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use shoal_protocol::alerts::MarkedAlert;
use shoal_protocol::{
    space_names::SpaceSelector,
    surfaces::Surface,
    threads::{Answer, NewPost, Post, ReactionName, Side, Thread, ThreadNumber},
};

use crate::{
    cli::{
        args::threads::PostArgs,
        ui::{self, Fallback},
    },
    client::threads,
    installed::{
        self,
        arguments::{arguments, replace_option},
    },
};
use shoal_protocol::references::WrittenIn;

pub(in crate::cli) struct Posting {
    pub(in crate::cli) thread: ThreadNumber,
    /// The text given inline; none with --body-file, --action or --in-chat.
    pub(in crate::cli) text: Option<String>,
    pub(in crate::cli) body_file: Option<PathBuf>,
    pub(in crate::cli) attach: Vec<String>,
    pub(in crate::cli) options: PostArgs,
}

pub(in crate::cli) async fn post<C: Prints<Thread>>(
    ctx: &CommandContext<C>,
    mut posting: Posting,
) -> Result<i32> {
    let from = super::acting_space(ctx).await?;
    if let Some(after) = posting.options.resume {
        return resume(ctx, posting.thread, after).await;
    }
    let thread = posting.thread;
    let wait = posting.options.wait;
    let attachments = crate::cli::commands::send::attachments(&posting.attach)?;
    shoal_protocol::files::check_sent(&attachments)?;
    let code = super::code_refs(std::mem::take(&mut posting.options.code))?;
    let edits = std::mem::take(&mut posting.options.edits);
    let post = new_post(posting)?;
    let posted = threads::post(
        &ctx.paths,
        thread,
        None,
        post,
        attachments,
        code,
        edits,
        from,
        WrittenIn::Here(ui::current_directory()?),
    );
    let posted = posted.await?;
    let mine = posted.posts.last().context("the post was not recorded")?;
    if !wait {
        let message = match mine.side {
            Some(side) => format!(
                "Posted in thread {}, for {}.",
                posted.number.thread(),
                posted.party(side.other())
            ),
            None => format!(
                "Posted in thread {} as a participant, for {} and {}.",
                posted.number.thread(),
                posted.party(Side::Opener),
                posted.party(Side::Holder)
            ),
        };
        ctx.emit(&message, posted.clone())?;
        return Ok(0);
    }
    let after = mine.id;
    let replied = await_reply(ctx, &posted, after, false).await?;
    print_reply(ctx, &replied, after).await
}

/// Replace the text of the post `post` of the thread `thread`, which you
/// wrote.
pub(in crate::cli) async fn amend<C: Prints<Thread>>(
    ctx: &CommandContext<C>,
    thread: ThreadNumber,
    post: u32,
    text: String,
) -> Result<i32> {
    let from = super::acting_space(ctx).await?;
    let written_in = WrittenIn::Here(ui::current_directory()?);
    let amended = threads::amend(&ctx.paths, thread, post, text, from, written_in).await?;
    let message = format!("Amended {}/post{post}.", amended.number.thread());
    ctx.emit(&message, amended)?;
    Ok(0)
}

/// Add your reaction `reaction` to the post `post` of the thread `thread`,
/// or remove it.
pub(in crate::cli) async fn react<C: Prints<Thread>>(
    ctx: &CommandContext<C>,
    thread: ThreadNumber,
    post: u32,
    reaction: ReactionName,
    remove: bool,
) -> Result<i32> {
    let from = super::acting_space(ctx).await?;
    let reacted = threads::react(&ctx.paths, thread, post, reaction, remove, from).await?;
    let verb = if remove { "Removed" } else { "Added" };
    let message = format!(
        "{verb} {reaction} on {}/post{post}.",
        reacted.number.thread()
    );
    ctx.emit(&message, reacted)?;
    Ok(0)
}

fn new_post(posting: Posting) -> Result<NewPost> {
    let Posting {
        text,
        body_file,
        options,
        ..
    } = posting;
    let text = match body_file {
        Some(path) => read_text(&path)?,
        None => text.unwrap_or_default(),
    };
    Ok(NewPost {
        text,
        ui: offered(&options)?,
        answer: (options.action).map(|action| answering(action, options.values)),
    })
}

fn read_text(path: &std::path::Path) -> Result<String> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    Ok(text.trim_end().to_owned())
}

fn offered(options: &PostArgs) -> Result<Option<Surface>> {
    if let Some(path) = &options.ui {
        let surface = Surface::parse(&read_text(path)?);
        return surface
            .with_context(|| format!("read the surface in {}", path.display()))
            .map(Some);
    }
    if options.choices.is_empty() {
        return Ok(None);
    }
    let (recommend, reason) = (options.recommend.as_deref(), options.reason.as_deref());
    Ok(Some(Surface::choices(&options.choices, recommend, reason)))
}

/// A key given more than once selects each of its values.
fn answering(action: String, values: Vec<(String, String)>) -> Answer {
    let mut given = serde_json::Map::new();
    for (key, value) in values {
        let value = serde_json::Value::String(value);
        match given.remove(&key) {
            None => given.insert(key, value),
            Some(serde_json::Value::Array(mut several)) => {
                several.push(value);
                given.insert(key, serde_json::Value::Array(several))
            }
            Some(first) => given.insert(key, serde_json::Value::Array(vec![first, value])),
        };
    }
    Answer {
        post: None,
        action,
        values: given,
    }
}

pub(in crate::cli) async fn post_in_chat<C: Prints<ChatMarked> + Prints<Thread>>(
    ctx: &CommandContext<C>,
    number: ThreadNumber,
) -> Result<i32> {
    super::refuse_workspace_processes(ctx)?;
    let space = ui::select_space(ctx, None, Fallback::OwnSpace).await?;
    let marked = threads::post_in_chat(&ctx.paths, space, number).await?;
    crate::cli::commands::send::in_chat::show(ctx, marked)
}

async fn resume<C: Prints<Thread>>(
    ctx: &CommandContext<C>,
    number: ThreadNumber,
    after: i64,
) -> Result<i32> {
    let thread = threads::show(&ctx.paths, number).await?;
    let replied = await_reply(ctx, &thread, after, true).await?;
    print_reply(ctx, &replied, after).await
}

/// Waits across daemon restarts; after an upgrade, the installed release
/// resumes the wait.
async fn await_reply<C: Prints<Thread>>(
    ctx: &CommandContext<C>,
    thread: &Thread,
    after: i64,
    restarted: bool,
) -> Result<Thread> {
    let (space, item) = addressed(thread);
    installed::resume_with(move || resume_arguments(after));
    threads::await_post(&ctx.paths, &space, item, after, None, restarted).await
}

/// The space and item that name `thread` to its machine, as a wait for a
/// reply and its read marks do: the first space that numbers it, the one
/// it was opened in while that one stays, with that space's number for
/// it, whichever number the reader gives it.
pub(super) fn addressed(thread: &Thread) -> (SpaceSelector, u32) {
    match thread.numbers.first() {
        Some(party) => (SpaceSelector::id(&party.space_id), party.number.item),
        None => (SpaceSelector::id(&thread.space_id), thread.number.item),
    }
}

fn resume_arguments(after: i64) -> Vec<std::ffi::OsString> {
    replace_option(arguments(), "--resume", &after.to_string())
}

/// Printed here, their alerts need not reach the agent again.
async fn print_reply<C: Prints<Thread>>(
    ctx: &CommandContext<C>,
    thread: &Thread,
    after: i64,
) -> Result<i32> {
    let replies: Vec<&Post> = (thread.replies_to(after).into_iter().flatten()).collect();
    let text = match (&replies[..], &thread.resolution) {
        ([], Some(resolution)) => format!(
            "Thread {} was {}.",
            thread.number.thread(),
            resolution.outcome.describe()
        ),
        (replies, _) => (replies.iter())
            .map(|post| reply_text(thread, post))
            .collect::<Vec<_>>()
            .join("\n"),
    };
    ctx.emit(&text, thread.clone())?;
    crate::stdout::flush()?;
    let read: Vec<MarkedAlert> = replies.iter().filter_map(|post| post.alert).collect();
    if !read.is_empty() {
        // A post names an alert of its thread's machine.
        let (space, _) = addressed(thread);
        crate::client::alerts::mark_read(&ctx.paths, read, space).await?;
    }
    Ok(0)
}

fn reply_text(thread: &Thread, post: &Post) -> String {
    let interaction = thread.interaction_lines(post).into_iter();
    std::iter::once(format!("{}: {}", post.author(), post.rendered_text()))
        .chain(interaction.map(|line| format!("  {line}")))
        .collect::<Vec<_>>()
        .join("\n")
}
