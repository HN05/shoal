use crate::cli::args::coordination::SendArgs;
use crate::cli::args::space_arg::SpaceArg;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::alerts::Delivered;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};

use crate::cli::args::conversations::{ConversationArg, conversation_arg};
use crate::cli::args::threads::PostArgs;
use crate::{
    cli::{
        context::Context,
        ui::{self, Acting, Fallback},
    },
    client::alerts,
    forge::items::attach::Attachment,
    repository::Selector,
};
use shoal_protocol::references::WrittenIn;
use shoal_protocol::{
    alerts::{ReachedSpace, RefusedSpace, Sent},
    files::NewFile,
    protocol::AlertTarget,
    threads::ThreadNumber,
};

pub(super) enum Sending {
    Alert(Option<String>),
    /// The turn's final message as an alert.
    AlertInChat,
    Post {
        thread: ThreadNumber,
        text: Option<String>,
    },
    /// The turn's final message as a post in this thread.
    PostInChat(ThreadNumber),
    /// A comment on an issue or PR, or a reply in the review thread of
    /// one of a PR's posts.
    Comment {
        to: ConversationArg,
        text: Option<String>,
    },
}

pub(super) struct Given {
    pub body_file: bool,
    pub in_chat: bool,
    pub attached: bool,
    pub recipients: bool,
    pub wake: bool,
}

/// A thread's number with text posts in that thread, as does a single argument
/// with `--body-file` or another post option, or one with `--attach` that
/// names a conversation. Any other single argument is an alert's text. A post
/// goes to the thread's other side, so it takes no recipients, and one from
/// the chat carries no files.
pub(super) fn sending(args: Vec<String>, post: &PostArgs, given: Given) -> Result<Sending> {
    let sending = sending_of(args, post, &given)?;
    let posts = matches!(sending, Sending::Post { .. } | Sending::PostInChat(_));
    if given.recipients && posts {
        bail!("a post goes to its thread's other side; --space, --all and --repo name an alert's");
    }
    if given.wake && posts {
        bail!("a post always wakes its thread's other side; --wake is an alert's");
    }
    if let Sending::Comment { to, .. } = &sending {
        ensure!(
            !given.recipients,
            "a comment goes to its issue or PR; --space, --all and --repo name an alert's"
        );
        ensure!(
            !post.given(),
            "a forge's conversation takes text and files; only a Shoal thread takes a post's other options"
        );
        ensure!(
            !given.wake,
            "a comment wakes no agent; --wake is an alert's"
        );
        if let ConversationArg::ItemPost { .. } = to {
            ensure!(
                !given.attached,
                "a reply in a review thread carries no files"
            );
        }
    }
    if given.attached && matches!(sending, Sending::PostInChat(_)) {
        bail!(
            "a post from your chat carries no files; post them with shoal send <thread> --attach"
        );
    }
    Ok(sending)
}

fn sending_of(args: Vec<String>, post: &PostArgs, given: &Given) -> Result<Sending> {
    let mut args = args.into_iter();
    Ok(match (args.next(), args.next()) {
        (_, Some(_)) if given.in_chat => {
            bail!("--in-chat takes no text: your turn's final message is the text")
        }
        (Some(to), None) if given.in_chat => match conversation(&to)? {
            ConversationArg::Thread(thread) => Sending::PostInChat(thread),
            _ => bail!("--in-chat posts your turn's final message in a Shoal thread"),
        },
        (None, None) if given.in_chat => Sending::AlertInChat,
        (Some(to), Some(text)) => to_conversation(conversation(&to)?, Some(text))?,
        (Some(to), None) if given.body_file || post.given() => {
            to_conversation(conversation(&to)?, None)?
        }
        (Some(to), None) if given.attached && !given.recipients => match conversation_arg(&to) {
            Ok(conversation) => to_conversation(conversation, None)?,
            Err(_) => Sending::Alert(Some(to)),
        },
        (text, _) if !post.given() => Sending::Alert(text),
        _ => bail!("name the thread to post in: shoal send <thread> \"<text>\""),
    })
}

fn conversation(text: &str) -> Result<ConversationArg> {
    conversation_arg(text).map_err(anyhow::Error::msg)
}

/// What sending `text` to `to` is: a post in a Shoal thread, or a comment
/// on an issue or PR or in a review thread.
fn to_conversation(to: ConversationArg, text: Option<String>) -> Result<Sending> {
    Ok(match to {
        ConversationArg::Thread(thread) => Sending::Post { thread, text },
        ConversationArg::ThreadPost { thread, .. } => {
            bail!("a post goes to its whole thread: shoal send {thread} \"<text>\"")
        }
        to => Sending::Comment { to, text },
    })
}

pub(super) enum Recipients {
    /// The agent of the named space, else the coordinator of the caller's
    /// own, or for the user's terminal the current or a picked space's.
    Space(Option<SpaceArg>),
    All,
    /// Every agent of the named repository's workspaces and chats, else the
    /// current one's or a picked one's.
    Repository(Option<String>),
}

impl LeafCommand for SendArgs {
    const PATH: &'static [&'static str] = &["send"];
    const EFFECT: Effect = Effect::Action;
    type Output = Delivered;
}

/// An alert's text as given: on the command line or in a file.
pub(super) struct Text {
    pub message: Option<String>,
    pub body_file: Option<PathBuf>,
}

pub(super) async fn send(
    ctx: &CommandContext<SendArgs>,
    recipients: Recipients,
    text: Text,
    attach: Vec<String>,
    wake: bool,
) -> Result<i32> {
    let message = message_text(text.message, text.body_file, !attach.is_empty())?;
    let attachments = attachments(&attach)?;
    let from = super::alerts::sending_space(ctx).await?;
    let to = target(ctx, recipients, &alerting()).await?;
    let written_in = WrittenIn::Here(ui::current_directory()?);
    let sent = (alerts::send(to, from, written_in, message, attachments, wake))
        .send(&ctx.paths)
        .await?;
    show_sent(ctx, sent)
}

/// The files are checked now and copied once the turn ends.
pub(super) async fn send_in_chat(
    ctx: &CommandContext<SendArgs>,
    recipients: Recipients,
    attach: Vec<String>,
    wake: bool,
) -> Result<i32> {
    super::alerts::refuse_workspace_processes(ctx)?;
    // Only an agent's turn has a final message, so the user's terminal is
    // refused before it picks a recipient.
    ensure!(
        ctx.paths.is_scoped(),
        "only an agent Shoal runs sends its turn's final message; give the text to shoal send instead"
    );
    let attachments = attachments(&attach)?;
    shoal_protocol::files::check_sent(&attachments)?;
    let to = target(ctx, recipients, &marking()).await?;
    let marked = (alerts::send_in_chat(to, attachments, wake))
        .send(&ctx.paths)
        .await?;
    in_chat::show(ctx, marked)
}

/// Where `recipients` sends: a process in a space of its own sends up
/// without a space; a picker offers the spaces `acting`, what the alert
/// sends to the picked one, reaches.
async fn target(ctx: &Context, recipients: Recipients, acting: &Acting) -> Result<AlertTarget> {
    Ok(match recipients {
        Recipients::Space(None) if super::alerts::in_own_space(ctx) => AlertTarget::Up,
        Recipients::Space(space) => {
            let space = ui::maybe_space_of(ctx, space).await?;
            AlertTarget::Space {
                space: ui::select_space(ctx, space, Fallback::Picker(acting)).await?,
            }
        }
        Recipients::All => AlertTarget::All { repository: None },
        Recipients::Repository(repository) => AlertTarget::All {
            repository: Some(chosen_repository(ctx, repository).await?),
        },
    })
}

fn show_sent(ctx: &CommandContext<SendArgs>, sent: Sent) -> Result<i32> {
    let refused = !sent.reached.refused.is_empty();
    ctx.show(sent, |sent| {
        let reached = &sent.reached;
        if let [id] = sent.alerts.as_slice() {
            outln!("Alert {} sent.", shoal_protocol::alerts::selector(*id));
        }
        if sent.user {
            outln!("It went to the user.");
        } else if sent.passed_up {
            outln!("Passed up to the coordinating agent on another machine.");
        } else if !sent.alerts.is_empty() && reached.is_empty() {
            outln!("It went to the coordinating agent.");
        } else if reached.is_empty() {
            outln!("No workspace or chat has an agent.");
        }
        show_reached("Sent to:", &reached.now);
        show_reached("Queued for when their agent next runs:", &reached.on_start);
        show_reached("Queued until an agent starts in:", &reached.without_agent);
        show_refused(&reached.refused);
    })?;
    Ok(i32::from(refused))
}

fn show_reached(heading: &str, spaces: &[ReachedSpace]) {
    if spaces.is_empty() {
        return;
    }
    outln!("{heading}");
    for space in spaces {
        outln!("  {}", reached_label(space));
    }
}

fn show_refused(refused: &[RefusedSpace]) {
    if refused.is_empty() {
        return;
    }
    outln!("Not sent to:");
    for refusal in refused {
        outln!("  {}: {}", reached_label(&refusal.space), refusal.error);
    }
}

fn reached_label(reached: &ReachedSpace) -> String {
    match reached.worktree {
        true => reached.space.label(),
        false => format!("{} (chat)", reached.space.label()),
    }
}

async fn chosen_repository(ctx: &Context, repository: Option<String>) -> Result<Selector> {
    match repository {
        Some(repository) => ui::named_repository(ctx, repository).await,
        None => {
            let repos = crate::client::repositories::list(&ctx.paths).await?;
            Ok(
                super::issues::current_repository(ctx, repos, "pass --repo <repository>")
                    .await?
                    .into(),
            )
        }
    }
}

/// Each file is checked before a space is picked.
pub(super) fn attachments(args: &[String]) -> Result<Vec<NewFile>> {
    args.iter()
        .map(|arg| {
            let given = Attachment::parse(arg, Path::new(""));
            let path = std::path::absolute(&given.path)
                .with_context(|| format!("read {}", given.path.display()))?;
            shoal_protocol::files::check_path(&path)?;
            let file = NewFile {
                path,
                title: given.alt,
            };
            file.check()?;
            Ok(file)
        })
        .collect()
}

/// The file's trailing newline is dropped. Empty when the `attached` files are
/// the alert.
fn message_text(
    message: Option<String>,
    body_file: Option<PathBuf>,
    attached: bool,
) -> Result<String> {
    match body_file {
        Some(path) => Ok(std::fs::read_to_string(&path)
            .with_context(|| format!("read {}", path.display()))?
            .trim_end()
            .to_owned()),
        None => message
            .or_else(|| attached.then(String::new))
            .context("give the text, --body-file or --attach"),
    }
}

pub(in crate::cli) mod in_chat;

/// The sender and text decide nothing of which spaces an alert reaches.
pub(super) fn alerting() -> Acting {
    Acting::request(|space| {
        alerts::send(
            AlertTarget::Space { space },
            None,
            WrittenIn::HERE,
            String::new(),
            Vec::new(),
            false,
        )
    })
}

pub(super) fn marking() -> Acting {
    Acting::request(|space| alerts::send_in_chat(AlertTarget::Space { space }, Vec::new(), false))
}

#[cfg(test)]
mod tests;
