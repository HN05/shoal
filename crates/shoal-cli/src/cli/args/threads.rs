use std::{path::PathBuf, str::FromStr};

use anyhow::{Context as _, Result, ensure};
use clap::{Args, Subcommand};

use crate::cli::args::BodyArgs;
use crate::cli::args::space_arg::SpaceArg;
use shoal_protocol::code::Lines;
use shoal_protocol::edits::EditNumber;
use shoal_protocol::reviews::Severity;
use shoal_protocol::threads::{OutcomeKind, ThreadKind, ThreadNumber, ThreadState};

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ThreadCommand {
    /// Open a thread and print its number; post in it with shoal send
    /// <thread> "<text>".
    ///
    /// From a space, the thread goes to its coordinator, else the user, or
    /// with --space to a space below it; the user opens one with a space.
    /// Nobody hears of an empty thread until its first post; --body or
    /// --code opens it with one.
    Open(ThreadOpenArgs),
    /// Give your role in a thread, as its opener or holder, to a space
    /// below you, or up to your coordinator or the user; the new party
    /// receives its posts from then on, and so do you unless --unlink.
    Forward(ThreadForwardArgs),
    /// Bring spaces into a thread as participants, space 0 for the user:
    /// each numbers the thread, is woken with --note, and receives its
    /// posts from then on.
    Invite(ThreadInviteArgs),
    /// Settle a thread with an outcome, or reopen it with --undo; its
    /// opener resolves it, or its holder one Shoal opened, such as a
    /// review's finding.
    Resolve(ThreadResolveArgs),
    /// Say which thread your edits from now on are for, until the next
    /// switch or the thread is resolved; without a thread, show the one
    /// they are for, or pick one on a terminal.
    Switch(ThreadSwitchArgs),
    /// Put edits into a thread, out of any other.
    Add(ThreadAddArgs),
    /// Take edits out of a thread.
    Remove(ThreadRemoveArgs),
    /// Choose a thread to read and reply to on a terminal, else list them.
    List(ThreadListArgs),
}

#[derive(Debug, Args)]
pub struct ThreadOpenArgs {
    /// A free-text name, such as "Which database should the cache use?"
    pub name: String,
    /// What the thread is for, which decides how it can end; without
    /// it, a comment of your pending review of the space, else a
    /// question.
    #[arg(long)]
    pub kind: Option<ThreadKind>,
    /// Space, a workspace or chat, that holds the thread.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// A file, or its lines as PATH:FIRST-LAST, in a worktree your
    /// scope reaches that the thread is about; repeat for more. The
    /// thread's opening post, its body or else its name, carries them at
    /// once.
    #[arg(long, value_name = "PATH[:FIRST-LAST]", value_hint = clap::ValueHint::FilePath)]
    pub code: Vec<CodeArg>,
    /// How much a comment of your pending review matters, which the
    /// review's tallies count.
    #[arg(long)]
    pub severity: Option<Severity>,
    #[command(flatten)]
    pub body: BodyArgs,
}

#[derive(Debug, Args)]
pub struct ThreadForwardArgs {
    /// Thread, such as s3/t2, or t2 for one of your own space.
    pub thread: ThreadNumber,
    /// Space, a workspace or chat, to give it to; omit to pass it up.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// A note for the new opener or holder, such as why it should take
    /// the thread on.
    #[arg(long)]
    pub note: Option<String>,
    /// Receive none of its later posts, which a forwarder otherwise
    /// does.
    #[arg(long)]
    pub unlink: bool,
}

#[derive(Debug, Args)]
pub struct ThreadInviteArgs {
    /// Thread, such as s3/t2, or t2 for one of your own space.
    pub thread: ThreadNumber,
    /// Spaces to invite, such as s12, or 0 for the user.
    #[arg(required = true)]
    pub spaces: Vec<SpaceArg>,
    /// What the invited parties should know, such as the plan to agree
    /// on; it is the invite's post, which their alert quotes.
    #[arg(long)]
    pub note: Option<String>,
}

#[derive(Debug, Args)]
pub struct ThreadResolveArgs {
    /// Thread, such as s3/t2, or t2 for one of your own space.
    pub thread: ThreadNumber,
    /// answered (a question), done (a request), fixed, false-positive,
    /// wont-fix or deferred (a review's finding), duplicate or
    /// withdrawn.
    #[arg(required_unless_present = "undo")]
    pub outcome: Option<OutcomeKind>,
    #[command(flatten)]
    pub data: OutcomeData,
    /// Reopen a resolved thread.
    #[arg(long, conflicts_with_all = ["outcome", "of", "reason", "issue"])]
    pub undo: bool,
}

#[derive(Debug, Args)]
pub struct ThreadSwitchArgs {
    /// Thread, such as s3/t4, or t4 for one of your own space: an
    /// open thread your space takes part in.
    #[arg(conflicts_with = "none")]
    pub thread: Option<ThreadNumber>,
    /// Your edits from now on are for no thread.
    #[arg(long)]
    pub none: bool,
    /// Space, a workspace or chat, whose agent's edits to switch;
    /// defaults to your own.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct ThreadAddArgs {
    /// Thread, such as s3/t4, or t4 for one of your own space.
    pub thread: ThreadNumber,
    /// Edit numbers, as shoal edits lists them, such as 12, or 3.12
    /// for edit 12 of space 3.
    #[arg(required = true)]
    pub edits: Vec<EditNumber>,
    /// Space whose edits bare numbers name; defaults to your own.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct ThreadRemoveArgs {
    /// Thread, such as s3/t4, or t4 for one of your own space.
    pub thread: ThreadNumber,
    /// Edit numbers, as shoal edits lists them.
    #[arg(required = true)]
    pub edits: Vec<EditNumber>,
    /// Space whose edits bare numbers name; defaults to your own.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct ThreadListArgs {
    /// Space, a workspace or chat, whose threads to list: those it opened,
    /// holds, held or linked. Defaults to your own space, or every thread
    /// from the user's terminal.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Which threads to list.
    #[arg(long, default_value = "open")]
    pub state: ThreadState,
    /// Print the list instead of opening the picker on a terminal.
    #[arg(short = 'p', long)]
    pub print: bool,
}

#[derive(Debug, Args)]
pub struct OutcomeData {
    /// The thread a duplicate repeats.
    #[arg(long, value_name = "THREAD", conflicts_with_all = ["reason", "issue"])]
    pub of: Option<ThreadNumber>,
    /// Why it was withdrawn, why a finding's claim is wrong
    /// (false-positive) or why its code stays (wont-fix).
    #[arg(long, conflicts_with = "issue")]
    pub reason: Option<String>,
    /// The issue whose work fixes a finding (deferred).
    #[arg(short = 'i', long, value_parser = super::issue_input)]
    pub issue: Option<crate::forge::items::reference::ItemInput>,
}

// Send's --pr and --issue name the space of an alert, which a post in a
// thread has none of.
#[derive(Debug, Default, Args)]
#[group(conflicts_with = "ItemSpace")]
pub struct PostArgs {
    /// Offer an interface to pick or fill in: an A2UI 1.0 createSurface
    /// message as JSON, of the components of A2UI's basic catalog, whose
    /// images name files sent with --attach.
    #[arg(long, value_name = "FILE", conflicts_with = "choices")]
    pub ui: Option<PathBuf>,
    /// Offer a possible answer as a button of the post's surface; repeat
    /// for each. The other side answers the Nth with --action N.
    #[arg(long = "choice", value_name = "CHOICE")]
    pub choices: Vec<String>,
    /// The choice the post recommends, by its text or number.
    #[arg(long, value_name = "CHOICE", requires = "choices")]
    pub recommend: Option<String>,
    /// Why it recommends it.
    #[arg(long, requires = "recommend")]
    pub reason: Option<String>,
    /// Answer the latest surface the other side posted with its action of
    /// this id, as the post lists them; text is never read as an action.
    #[arg(long, value_name = "ID", allow_hyphen_values = true)]
    pub action: Option<String>,
    /// A value the action takes, such as name=Ada; repeat a key to select
    /// several options, or leave it empty, as tags=, to select none.
    #[arg(
        long = "value",
        value_name = "KEY=VALUE",
        requires = "action",
        value_parser = parse_value,
        allow_hyphen_values = true
    )]
    pub values: Vec<(String, String)>,
    /// A file, or its lines as PATH:FIRST-LAST, in a worktree your scope
    /// reaches that the post points at; repeat for more. The other side
    /// receives each at its lines then; --attach sends a copy instead.
    #[arg(long, value_name = "PATH[:FIRST-LAST]", value_hint = clap::ValueHint::FilePath)]
    pub code: Vec<CodeArg>,
    /// Edits, as shoal edits numbers them, that the post points at,
    /// such as 12,14, or 3.12 for edit 12 of space 3; the other side
    /// receives their diff where their code is then.
    #[arg(long, value_name = "EDITS", value_delimiter = ',')]
    pub edits: Vec<EditNumber>,
    /// Wait for the other side's next post and print it.
    #[arg(long)]
    pub wait: bool,
    /// Continue waiting after this post, as the installed release does after
    /// an upgrade restarted the daemon.
    #[arg(long, hide = true, value_name = "POST")]
    pub resume: Option<i64>,
}

impl PostArgs {
    pub fn given(&self) -> bool {
        self.ui.is_some()
            || !self.choices.is_empty()
            || self.action.is_some()
            || !self.code.is_empty()
            || !self.edits.is_empty()
            || self.wait
            || self.resume.is_some()
    }
}

/// A `--value KEY=VALUE`, split at its first `=`.
fn parse_value(text: &str) -> Result<(String, String)> {
    let (key, value) = (text.split_once('='))
        .with_context(|| format!("{text} is no KEY=VALUE, such as name=Ada"))?;
    Ok((key.to_owned(), value.to_owned()))
}

/// A place in code `--code` names: a path, and its lines after the last
/// colon when they read as lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeArg {
    pub path: PathBuf,
    pub lines: Option<Lines>,
}

impl FromStr for CodeArg {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let (path, lines) = match text.rsplit_once(':') {
            Some((path, lines)) => match lines.parse() {
                Ok(lines) => (path, Some(lines)),
                Err(_) => (text, None),
            },
            None => (text, None),
        };
        ensure!(!path.is_empty(), "name a file, as PATH or PATH:FIRST-LAST");
        Ok(Self {
            path: path.into(),
            lines,
        })
    }
}

#[cfg(test)]
mod tests;
