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
};
use shoal_protocol::references::WrittenIn;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    alerts::{MissingSpace, Reached, ReachedSpace, Recipient, RefusedSpace, Sent},
    files::NewFile,
    protocol::AlertTarget,
    threads::ThreadNumber,
};
use shoal_selectors::{Kind, Position, Refusal};

pub(super) enum Sending {
    /// An alert to the spaces `to` names, or without it up to the
    /// coordinator or to a picked space.
    Alert {
        to: Option<SpaceArg>,
        text: Option<String>,
    },
    /// The turn's final message as an alert.
    AlertInChat(Option<SpaceArg>),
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

/// What a send's first argument may name.
const SENT_TO: Position =
    Position::of(&[Kind::Space, Kind::Thread, Kind::Post, Kind::Issue, Kind::Pr]);

/// What a send's first argument names.
enum To {
    Conversation(ConversationArg),
    /// A space or a set of spaces.
    Spaces(SpaceArg),
}

pub(super) struct Given {
    pub body_file: bool,
    pub in_chat: bool,
    pub attached: bool,
    pub wake: bool,
}

/// A target with text sends to that target, as does a single target with
/// `--body-file` or another post option, or with `--attach` where it names
/// a target. Any other single argument is an alert's text. A post goes to
/// the thread's other side, and one from the chat carries no files.
pub(super) fn sending(args: Vec<String>, post: &PostArgs, given: Given) -> Result<Sending> {
    let sending = sending_of(args, post, &given)?;
    let posts = matches!(sending, Sending::Post { .. } | Sending::PostInChat(_));
    if given.wake && posts {
        bail!("a post always wakes its thread's other side; --wake is an alert's");
    }
    let alerts = matches!(sending, Sending::Alert { .. } | Sending::AlertInChat(_));
    if alerts && post.given() {
        bail!("name the thread to post in: shoal send <thread> \"<text>\"");
    }
    if let Sending::Comment { to, .. } = &sending {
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
        (Some(to), None) if given.in_chat => match to_of(&to)? {
            To::Conversation(ConversationArg::Thread(thread)) => Sending::PostInChat(thread),
            To::Spaces(spaces) => Sending::AlertInChat(Some(spaces)),
            To::Conversation(_) => {
                bail!("--in-chat sends your turn's final message to a Shoal thread or to spaces")
            }
        },
        (None, None) if given.in_chat => Sending::AlertInChat(None),
        (Some(to), Some(text)) => sending_to(to_of(&to)?, Some(text))?,
        (Some(to), None) if given.body_file || post.given() => sending_to(to_of(&to)?, None)?,
        (Some(to), None) if given.attached => match to_of(&to) {
            Ok(to) => sending_to(to, None)?,
            Err(_) => Sending::Alert {
                to: None,
                text: Some(to),
            },
        },
        (text, _) => Sending::Alert { to: None, text },
    })
}

/// Whether a send goes to what `text` names.
pub(in crate::cli) fn sends_to(text: &str) -> bool {
    to_of(text).and_then(|to| sending_to(to, None)).is_ok()
}

/// What `text` names to send to: a thread, issue, PR or one of their posts,
/// else a space or a set of spaces.
fn to_of(text: &str) -> Result<To> {
    if let Ok(conversation) = conversation_arg(text) {
        return Ok(To::Conversation(conversation));
    }
    // Several kinds fit here, so a bare number takes no space.
    if let Err(refusal @ Refusal::NoKind { .. }) = SENT_TO.parse(text) {
        bail!(refusal);
    }
    match SpaceArg::parse(text) {
        Ok(SpaceArg::Item(_)) => {
            bail!("name an issue's or PR's spaces as a set, such as i42/s or pr42/s")
        }
        Ok(spaces) => Ok(To::Spaces(spaces)),
        Err(_) => bail!(
            "`{text}` names nothing to send to: give a space or set of spaces, such as s12 or s3/s, a thread, such as t2, or an issue or PR, such as pr42"
        ),
    }
}

/// What sending `text` to `to` is: an alert to spaces, a post in a Shoal
/// thread, or a comment on an issue or PR or in a review thread.
fn sending_to(to: To, text: Option<String>) -> Result<Sending> {
    Ok(match to {
        To::Spaces(spaces) => Sending::Alert {
            to: Some(spaces),
            text,
        },
        To::Conversation(ConversationArg::Thread(thread)) => Sending::Post { thread, text },
        To::Conversation(ConversationArg::ThreadPost { thread, .. }) => {
            bail!("a post goes to its whole thread: shoal send {thread} \"<text>\"")
        }
        To::Conversation(to) => Sending::Comment { to, text },
    })
}

impl LeafCommand for SendArgs {
    const PATH: &'static [&'static str] = &["send"];
    const EFFECT: Effect = Effect::Action;
    type Output = Delivered;

    fn answer(&self) -> Option<bool> {
        Some(self.confirmation.yes)
    }
}

/// An alert's text as given: on the command line or in a file.
pub(super) struct Text {
    pub message: Option<String>,
    pub body_file: Option<PathBuf>,
}

pub(super) async fn send(
    ctx: &CommandContext<SendArgs>,
    to: Option<SpaceArg>,
    text: Text,
    attach: Vec<String>,
    wake: bool,
) -> Result<i32> {
    let message = message_text(text.message, text.body_file, !attach.is_empty())?;
    let attachments = attachments(&attach)?;
    let from = super::alerts::sending_space(ctx).await?;
    let to = target(ctx, to, &alerting()).await?;
    let written_in = WrittenIn::Here(ui::current_directory()?);
    let sent = (alerts::send(to, from, written_in, message, attachments, wake))
        .send(&ctx.paths)
        .await?;
    show_sent(ctx, sent)
}

/// The files are checked now and copied once the turn ends.
pub(super) async fn send_in_chat(
    ctx: &CommandContext<SendArgs>,
    to: Option<SpaceArg>,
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
    let to = target(ctx, to, &marking()).await?;
    let marked = (alerts::send_in_chat(to, attachments, wake))
        .send(&ctx.paths)
        .await?;
    in_chat::show(ctx, marked)
}

/// Where an alert to `to` goes: a space, or each member of a set that
/// `acting` reaches but the sender's own space, which the user confirms
/// first. Without `to`, a process in a space of its own
/// sends up, and a picker offers the spaces `acting`, what the alert sends
/// to the picked one, reaches.
async fn target(ctx: &Context, to: Option<SpaceArg>, acting: &Acting) -> Result<AlertTarget> {
    Ok(match to {
        None if super::alerts::in_own_space(ctx) => AlertTarget::Up,
        Some(SpaceArg::Set(set)) => {
            let own = match super::alerts::in_own_space(ctx) {
                true => match super::alerts::own_space(ctx).await? {
                    SpaceSelector::Id(id) => Some(id),
                    _ => None,
                },
                false => None,
            };
            AlertTarget::Spaces {
                spaces: ui::confirmed_members_but(ctx, set, acting, own.as_ref()).await?,
            }
        }
        space => {
            let space = ui::maybe_space_of(ctx, space).await?;
            AlertTarget::Space {
                space: ui::select_space(ctx, space, Fallback::Picker(acting)).await?,
            }
        }
    })
}

fn show_sent(ctx: &CommandContext<SendArgs>, sent: Sent) -> Result<i32> {
    let refused = !(sent.reached.refused.is_empty() && sent.reached.missing.is_empty());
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
        for (heading, spaces) in reached_groups(reached) {
            show_reached(heading, &spaces);
        }
        show_refused(&reached.refused, &reached.missing);
    })?;
    Ok(i32::from(refused))
}

/// The spaces an alert reached under the heading of each group: whether it
/// wakes their agent, and when the agent receives it.
fn reached_groups(reached: &Reached) -> [(&'static str, Vec<&ReachedSpace>); 5] {
    [
        ("Wakes the agent in:", waking(&reached.now, true)),
        (
            "Waits for the agent's next activity in:",
            waking(&reached.now, false),
        ),
        (
            "Queued to wake the agent when it runs in:",
            waking(&reached.on_start, true),
        ),
        (
            "Queued for when their agent next runs:",
            waking(&reached.on_start, false),
        ),
        (
            "Queued until an agent starts in:",
            reached.without_agent.iter().collect(),
        ),
    ]
}

fn waking(spaces: &[ReachedSpace], wakes: bool) -> Vec<&ReachedSpace> {
    spaces.iter().filter(|space| space.wakes == wakes).collect()
}

fn show_reached(heading: &str, spaces: &[&ReachedSpace]) {
    if spaces.is_empty() {
        return;
    }
    outln!("{heading}");
    for space in spaces {
        outln!("  {}", space_label(&space.space, space.worktree));
    }
}

fn show_refused(refused: &[RefusedSpace], missing: &[MissingSpace]) {
    if refused.is_empty() && missing.is_empty() {
        return;
    }
    outln!("Not sent to:");
    for refusal in refused {
        let label = space_label(&refusal.space, refusal.worktree);
        outln!("  {label}: {}", refusal.error);
    }
    for missing in missing {
        outln!("  {}: {}", missing.space, missing.error);
    }
}

fn space_label(space: &Recipient, worktree: bool) -> String {
    match worktree {
        true => space.label(),
        false => format!("{} (chat)", space.label()),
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
