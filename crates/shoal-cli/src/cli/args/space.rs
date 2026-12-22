use std::ffi::OsString;

use clap::{Args, Subcommand};

use crate::cli::args::space_arg::SpaceArg;
use crate::cli::list_status;

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum SpaceCommand {
    /// Open the agent's working directory in a desktop app.
    ///
    /// A workspace opens in its worktree, a chat in the worktree or
    /// checkout it runs in, or in root_dir for a chat without a repository.
    /// The app runs untracked: Shoal gives it no instructions, scope or
    /// mode, and cleanup does not see its activity.
    Open(OpenArgs),
    /// Show messages, approvals, failures and work awaiting review.
    Inbox(InboxArgs),
    /// Choose a space or list ongoing work.
    List(ListArgs),
    /// Show space activity, linked issues and PRs, or daemon status.
    ///
    /// Specify a space to see its activity. For a workspace, Shoal also shows changes
    /// and resources. Without a target, Shoal shows the current space or, outside a
    /// space, daemon status. The command exits with code 1 if the daemon is offline.
    ///
    /// Any other selector shows one line per entity it names: `shoal status pr12`,
    /// `shoal status m1/s` or `shoal status r12/ci:failed`. Find the spaces that
    /// link an issue, PR or CI run by its URL, or by a step such as `i42/s`. Use
    /// `shoal status resource <pool-or-member>` to find workspaces that hold a
    /// resource.
    Status(StatusArgs),
    /// Show events for a space or the entire daemon.
    ///
    /// Without a target, Shoal shows the current space's log. Outside a space, Shoal
    /// shows events from all spaces and the daemon. Use a removed space's ID to read
    /// its log while available. Events appear oldest first in local time.
    Log(LogArgs),
    /// Edit labels or set a space's name, priority or blockers.
    ///
    /// Use the current space or pick one on a terminal. Without an edit,
    /// prompt for a name. A name changes lists and tabs. The branch,
    /// worktree directory and terminal session keep their names.
    Set(SetArgs),
    /// Change a space's parent or use 0 to move it to the top level.
    ///
    /// Only its parent changes. Removing a space removes
    /// the spaces below it, so move a child away first to keep it. Scoped
    /// processes move only the spaces below their own, into a parent their
    /// scope reaches.
    Reparent(ReparentArgs),
    /// Give an agent read access to other worktrees.
    ///
    /// The reader is the space this runs in, else the one --space names,
    /// else a picker. It keeps its own working directory and changes
    /// nothing in the spaces it reads. Its agent tool gets the new
    /// directories once its agent starts again. Removing, converting or
    /// moving a space it reads ends the reading and tells it.
    Read(ReadArgs),
    /// Revoke an agent's read access to other worktrees.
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
    /// A space's selector, such as s3, or ID; any other selector, such as
    /// pr12 or m1/s, for one line per entity; an issue, PR or CI run's URL,
    /// for the spaces that link it; or resource.
    #[arg(value_name = "TARGET")]
    pub space: Option<String>,
    /// The pool or member name after resource.
    pub item: Option<String>,
    #[command(flatten)]
    pub page: crate::cli::args::PageArgs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetTarget {
    Space(SpaceArg),
    Entity(shoal_protocol::labels::EditTarget),
}

impl std::str::FromStr for SetTarget {
    type Err = anyhow::Error;
    fn from_str(word: &str) -> anyhow::Result<Self> {
        match shoal_protocol::labels::EditTarget::parse(word) {
            Some(target) => Ok(Self::Entity(target)),
            None => SpaceArg::parse(word).map(Self::Space),
        }
    }
}

#[derive(Debug, Args)]
pub struct SetArgs {
    /// Name a space or a label owner such as r12, m., w3, profile.codex or resource.gpu.
    pub space: Option<SetTarget>,
    /// Add a label. Repeat for more or omit the value to pick one.
    #[arg(long, num_args = 0..=1, value_name = "LABEL", conflicts_with = "request_name")]
    pub add_label: Option<Vec<String>>,
    /// Remove this exact label. Repeat for more or omit the value to pick one.
    #[arg(long, num_args = 0..=1, value_name = "LABEL", conflicts_with = "request_name")]
    pub remove_label: Option<Vec<String>>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Set the display name to one line up to 40 columns wide.
    #[arg(long)]
    pub name: Option<shoal_protocol::space_names::SpaceName>,
    /// Ask the running agent to choose and set a name.
    #[arg(
        long,
        conflicts_with_all = [
            "name",
            "priority",
            "add_blocker",
            "remove_blocker",
            "agent_tiers",
            "agent_switch",
            "agent_defaults",
        ]
    )]
    pub request_name: bool,
    /// Set queue priority to low (25), normal (50), urgent (75) or 0 to 100.
    /// A scoped agent can give at most its own priority.
    #[arg(long)]
    pub priority: Option<shoal_protocol::priority::Priority>,
    /// Wait for a space, queued agent, issue, PR or CI run. Repeat for more.
    #[arg(long, value_name = "TARGET")]
    pub add_blocker: Vec<String>,
    /// Stop waiting for this target. Repeat for more.
    #[arg(long, value_name = "TARGET")]
    pub remove_blocker: Vec<String>,
    /// Explain all additions in one line.
    #[arg(long, requires = "add_blocker")]
    pub reason: Option<String>,
    /// Apply only the priority to spaces below this one on every machine.
    #[arg(long, requires = "priority")]
    pub recursive: bool,
    #[command(flatten)]
    pub agent_settings: crate::cli::args::AgentSettingsArgs,
    /// Drop the space's own agent tiers and switch, so it follows its
    /// mode's.
    #[arg(long, conflicts_with_all = ["agent_tiers", "agent_switch"])]
    pub agent_defaults: bool,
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
    /// Read this machine's log, including daemon events. Use --all for every event kind.
    /// Give its number, name or ID. Omit the value for this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "", conflicts_with_all = ["space", "ItemSpace"])]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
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
