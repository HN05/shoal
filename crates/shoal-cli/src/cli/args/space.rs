use std::ffi::OsString;

use clap::{Args, Subcommand};

use crate::cli::args::space_arg::SpaceArg;
use crate::cli::list_status;

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum SpaceCommand {
    /// Open a space in a desktop app, in the directory its agent works in.
    ///
    /// A workspace opens in its worktree, a chat in the worktree or
    /// checkout it runs in, or in root_dir for a chat without a repository.
    /// The app runs untracked: Shoal gives it no instructions, scope or
    /// mode, and cleanup does not see its activity.
    Open(OpenArgs),
    /// List what needs you: threads, approvals, agents needing input, failures and ready work.
    Inbox(InboxArgs),
    /// Pick a space from the ongoing work, or print the list.
    List(ListArgs),
    /// Show a space's activity and issue and PR state, and a workspace's
    /// changes and resources, or Shoal's status outside a space.
    ///
    /// Name a workspace or chat, find on every machine the spaces assigned
    /// an issue or PR or that opened one or a CI run, or the workspaces that
    /// hold a resource, one line each: `status pr12`,
    /// `status ci2765`, `status <issue-PR-or-run-URL>`,
    /// `status resource <pool-or-member>`. Without a target, shows the space
    /// this runs in, else the daemon: its PID, version and unread
    /// notifications, stalled file access and failing cleanup; it exits 1
    /// when the daemon is not running.
    Status(StatusArgs),
    /// Show a space's log: its creation, agent, work, issues and PRs,
    /// threads, approvals and alerts, and the spaces below it; or Shoal's
    /// log outside a space.
    ///
    /// Without a space, shows the log of the space this runs in, else
    /// Shoal's: every space's entries, each naming its space, with the
    /// daemon's starts and stops, config reloads and cleanup runs. A removed
    /// space is selected by its ID while its log lasts. Entries print
    /// oldest first, by local time.
    Log(LogArgs),
    /// Give a space a new name, which lists and the tabs Shoal opens for it
    /// show.
    ///
    /// Without a space, renames the space this runs in, else offers a
    /// picker. Without arguments, picks the space and asks for its name.
    /// With --request, asks the space's running agent to choose a name that
    /// fits the work and set it. The worktree directory, branch and zmx
    /// session keep their names; `shoal branch rename` renames a
    /// workspace's Git branch instead.
    #[command(allow_missing_positional = true)]
    Rename(RenameArgs),
    /// Move a space, with the spaces below it, below another space, or to
    /// the top level with 0 as the parent.
    ///
    /// Only its parent changes. Removing a space removes
    /// the spaces below it, so move a child away first to keep it. Scoped
    /// processes move only the spaces below their own, into a parent their
    /// scope reaches.
    Reparent(ReparentArgs),
    /// Read the worktrees of other spaces: their agent tools get each one
    /// as a readable directory.
    ///
    /// The reader is the space this runs in, else the one --space names,
    /// else a picker. It keeps its own working directory and changes
    /// nothing in the spaces it reads. Its agent tool gets the new
    /// directories once its agent starts again. Removing, converting or
    /// moving a space it reads ends the reading and tells it.
    Read(ReadArgs),
    /// Stop reading the worktrees of other spaces.
    Unread(UnreadArgs),
}

#[derive(Debug, Args)]
pub struct UnreadArgs {
    #[command(flatten)]
    pub reading: ReadArgs,
}

#[derive(Debug, Args)]
pub struct ReadArgs {
    /// The spaces whose worktrees to read, by number or ID.
    #[arg(required = true, value_name = "SPACE")]
    pub reads: Vec<shoal_protocol::space_names::SpaceSelector>,
    /// The reader, by number or ID; defaults to the current space, or a
    /// picker.
    #[arg(short = 's', long)]
    pub space: Option<shoal_protocol::space_names::SpaceSelector>,
}

#[derive(Debug, Args)]
pub struct OpenArgs {
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// The app to open the space in: claude (macOS), codex or t3;
    /// defaults to app.default, else the only one installed, else a
    /// picker.
    #[arg(long, value_enum)]
    pub app: Option<DesktopApp>,
    /// Arguments forwarded to the app's launcher.
    #[arg(last = true)]
    pub args: Vec<OsString>,
}

#[derive(Debug, Args)]
pub struct InboxArgs {
    /// List only this registered repository's items.
    #[arg(short = 'r', long = "repo")]
    pub repository: Option<String>,
    /// Print the list instead of opening the picker, as filters and JSON do.
    #[arg(short = 'p', long)]
    pub print: bool,
}

#[derive(Debug, Args)]
pub struct ListArgs {
    /// List only the running chats.
    #[arg(long)]
    pub chats: bool,
    /// List only this registered repository's workspaces, chats and agents.
    #[arg(short = 'r', long = "repo")]
    pub repository: Option<String>,
    /// List only workspaces, chats and agents with this status; repeat or separate with commas.
    #[arg(long, value_delimiter = ',')]
    pub status: Vec<list_status::ListStatus>,
    /// Print the list instead of opening the picker, as filters and JSON do.
    #[arg(short = 'p', long)]
    pub print: bool,
    /// Also list hidden spaces, such as space 0 and seed builds' task spaces.
    #[arg(long)]
    pub hidden: bool,
    /// List only the spaces and queued agents of this joined machine, by the number, name or ID
    /// shoal network ls shows; without a value, this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
}

#[derive(Debug, Args)]
pub struct StatusArgs {
    /// A space's selector, such as s3, or ID; an issue, PR or CI run's
    /// selector, such as pr12, or URL, for the spaces that link it; or
    /// resource.
    #[arg(value_name = "TARGET")]
    pub space: Option<String>,
    /// The pool or member name after resource.
    pub item: Option<String>,
    #[command(flatten)]
    pub page: crate::cli::args::PageArgs,
}

#[derive(Debug, Args)]
pub struct RenameArgs {
    /// The space's number, ID or issue or PR URL.
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Free text on one line, at most 40 columns wide; names may repeat.
    pub name: Option<String>,
    /// Ask the space's agent to choose the name; a single argument then
    /// names the space.
    #[arg(long, conflicts_with = "space")]
    pub request: bool,
}

#[derive(Debug, Args)]
pub struct ReparentArgs {
    /// The space to move, by number or ID.
    pub space: shoal_protocol::space_names::SpaceSelector,
    /// The space it goes below, by number or ID; 0 makes it top-level.
    pub parent: shoal_protocol::space_names::SpaceSelector,
}

#[derive(Debug, Args)]
pub struct LogArgs {
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Show every event Shoal recorded, such as agent turn states,
    /// forge comments and checks, demos and attached files.
    #[arg(short = 'A', long)]
    pub all: bool,
    /// Show the newest this many entries.
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=1000))]
    pub limit: u32,
    /// Keep printing new entries as Shoal records them.
    #[arg(long)]
    pub follow: bool,
}

pub use crate::config::repo::DesktopApp;
