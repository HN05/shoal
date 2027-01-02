use shoal_ids::execution_ids::ExecutionId;
use std::{ffi::OsString, path::PathBuf};

use clap::{Args, Subcommand};

use crate::cli::args::space_arg::SpaceArg;
use crate::{
    agent::Agent,
    cli::args::{AgentParser, SpaceTargetArgs, permission_assignment},
    sessions::HostName,
};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::worktree_ids::WorktreeNumber;
use shoal_protocol::hub::MachineSelector;
use shoal_protocol::space_names::SpaceSelector;

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum SessionsCommand {
    /// Resume the agents of spaces.
    ///
    /// Queues the restore of a stopped agent, which the daemon starts as `max_heavy_agents`
    /// allows: where the agent stopped, otherwise in a background place of the terminal host it
    /// was queued from or of `terminal.default_host`, such as a Herdr tab or a detached zmx
    /// session. An asleep agent's restore waits only for its turn in the queue, a turn
    /// `shoal interrupt` ended continues, the last session of an agent that exited on its
    /// own continues, and a launch that failed to start queues again as it was. Stopped commands
    /// are listed.
    ///
    /// Without a space, resumes the current one when its agent can resume; otherwise picks among
    /// the spaces whose agent can resume, or lists them without a terminal. `--all` resumes every
    /// space with a stopped agent whose assignment is not done.
    Resume(ResumeArgs),
    /// Reopen removed spaces or worktrees, return a workspace to a checkpoint, or discard a
    /// space's agent.
    ///
    /// A removed space, named by its ID, opens again with its unsaved files and links, and its
    /// agents resume as `shoal resume` resumes them. A space that is not removed is refused,
    /// naming `shoal resume`. Without a space, picks among the removed spaces, or lists them
    /// without a terminal.
    ///
    /// A worktree `shoal worktree rm` removed, named as w12, opens again with its unsaved files
    /// and number, and each space left that had access to it gets that access back with its
    /// hold. Its worker works there again when its agent never ran; a worker with a saved agent
    /// gets write access and stays in the repository checkout. The caller must control one of
    /// those spaces.
    ///
    /// `--from` continues the spaces shoal move wrote to a file, in the repository with the
    /// same origin, cloned from it when none is registered: each space is recorded as removed
    /// and opens again under its ID, one with a worktree fetching the default branch when the
    /// file builds on commits the repository lacks, any other in the repository's checkout, or
    /// in root_dir without a repository, and their agents resume. The spaces a file carries
    /// open after it, parents first, each below its parent. The agents' session files go where
    /// the agents look for them; a session the file lacks continues only on the machine that
    /// wrote it, which --keep-sessions and --new-sessions override. `-` reads standard input,
    /// and a directory each .shoal file in it.
    Restore(RestoreArgs),
    /// Restart running agents in new terminals, resuming their sessions.
    ///
    /// An agent in a turn restarts once the turn ends, unless --now interrupts
    /// it, and an idle one restarts at once. Agents restart together and run
    /// the agent's current binary; commands keep running. A space's agent may
    /// restart itself. A space without a worktree restarts in a background
    /// place, as shoal resume resumes it. A newer restart of a space replaces
    /// the pending one with all its options but its permissions, which stay
    /// unless it sets them again.
    Restart(RestartArgs),
    /// Stop all work on this machine and send it to other machines, admitting nothing new.
    ///
    /// The pause lasts through daemon restarts until shoal unpause. Every agent stops as shoal
    /// stop stops it, saving its session, and the spaces with something to do, an agent working or
    /// waiting to be restored, go to the network's other connected machines; the CI jobs this
    /// machine runs end to run again elsewhere, reviews wait in the queue, and demos stop. An
    /// alert names where each space went, or why it stays.
    Pause(PauseArgs),
    /// Admit work on this machine again after shoal pause.
    ///
    /// The agent queue restores the agents the pause stopped here, and the machine retires its
    /// copies of the spaces that went to other machines.
    Unpause(UnpauseArgs),
    /// Temporarily override this machine's keep_awake setting.
    ///
    /// The level holds until the time --for or --until gives, or else until the machine next
    /// wakes from sleep; the config's keep_awake then holds again. A later shoal caffeinate
    /// replaces it, and it lasts through daemon restarts. Without a level on a terminal, choose
    /// one, with the level in effect marked. A closed lid still sleeps a Mac that is not in
    /// closed-display mode.
    Caffeinate(CaffeinateArgs),
    /// List the agent queue, or start or cancel an entry.
    ///
    /// The queue holds the agent launches and restores of every repository
    /// waiting for a heavy slot under max_heavy_agents, named by workspace. Without a
    /// command or filter on a terminal, choose an entry, then an action.
    #[command(args_conflicts_with_subcommands = true)]
    Queue(QueueArgs),
    /// Attach this terminal to a space's agent session; Ctrl-\ detaches zmx.
    ///
    /// Terminal agents run in sessions of a terminal host, such as zmx
    /// sessions, that keep running after their terminal closes or detaches.
    /// Without a target, attaches the session of the space the command runs
    /// for, else offers a picker; `.` names the workspace you are in. An agent
    /// that sleeps or is stopped wakes at once, whatever the agent limits, and
    /// attaches once it runs.
    Attach(AttachArgs),
    /// Start, open, list and stop demos.
    ///
    /// A demo is a command Shoal keeps running in a workspace for you to try:
    /// a terminal app, a web server or a simulator app.
    Demo {
        #[command(flatten)]
        help: DemoHelpArgs,
        #[command(subcommand)]
        command: Option<DemoCommand>,
    },
    /// Manage triggers that start agents automatically.
    ///
    /// A trigger is `[triggers.NAME]` config: a source, such as a timer,
    /// whose firings start an agent as shoal start would. These commands
    /// change a trigger's runtime state, never the config, and act on the
    /// triggers of the repository this runs in, or that --repo names, and
    /// the global config's.
    Trigger {
        #[command(subcommand)]
        command: TriggerCommand,
    },
}

#[derive(Debug, Args)]
pub struct ResumeArgs {
    #[command(flatten)]
    pub targets: SpaceTargetArgs,
    /// Select a stopped execution when the space has several records.
    #[arg(long, conflicts_with_all = ["all", "machines"])]
    pub execution: Option<ExecutionId>,
    /// Start at once regardless of the agent limits, where each agent
    /// stopped or in the background.
    #[arg(long)]
    pub now: bool,
    /// Resume one agent in this terminal at once, regardless of the
    /// agent limits.
    #[arg(short = 'f', long, conflicts_with_all = ["all", "machines"])]
    pub focus: bool,
    /// Set a permission of the resumed agents, as KEY=VALUE such as
    /// push=direct, whatever their mode allows; KEY=mode drops the value
    /// given before, and keys left out keep theirs. Repeatable. A
    /// space's agent gives only what it holds itself.
    #[arg(
        long = "permission",
        value_name = "KEY=VALUE",
        value_parser = permission_assignment,
        conflicts_with_all = ["all", "machines", "queue_entry"]
    )]
    pub permissions: Vec<crate::config::permissions::PermissionChange>,
    /// The queue entry whose slot the resumed agent takes, for the
    /// daemon's start of a queued restore.
    #[arg(long, hide = true, requires_all = ["execution", "focus"])]
    pub queue_entry: Option<shoal_ids::queue_entry_ids::QueueEntryId>,
    /// A file to remove once this place runs the queued restore, by which
    /// the process that opened the place learns of it.
    #[arg(long, hide = true, requires = "queue_entry")]
    pub ran: Option<std::path::PathBuf>,
    /// The host that opened this place in the background for this
    /// resume, which records it as the space's before resuming.
    #[arg(long, hide = true, requires = "queue_entry")]
    pub opened_in: Option<HostName>,
    /// The host whose place, opened in the background for this resume,
    /// closes once the space is done.
    #[arg(long, hide = true, requires = "queue_entry")]
    pub close_in: Option<HostName>,
}

/// What `shoal restore` opens again: a removed space, or a removed
/// worktree, which `w12` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreTarget {
    Space(SpaceArg),
    Worktree(WorktreeNumber),
}

impl RestoreTarget {
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        match super::worktree_number(text) {
            Some(number) => number.map(Self::Worktree),
            None => SpaceArg::parse(text).map(Self::Space),
        }
    }
}

impl clap::builder::ValueParserFactory for RestoreTarget {
    type Parser = fn(&str) -> anyhow::Result<Self>;

    fn value_parser() -> Self::Parser {
        Self::parse
    }
}

#[derive(Debug, Args)]
pub struct RestoreArgs {
    #[arg(value_name = "SPACE")]
    pub space: Vec<RestoreTarget>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Discard the agents of every space with one, with --discard-agent.
    #[arg(
        short = 'A',
        long,
        conflicts_with_all = ["space", "ItemSpace"],
        requires = "discard_agent"
    )]
    pub all: bool,
    /// Discard the agents of the spaces of this joined machine instead, as --all does here,
    /// with --discard-agent, by the number or name shoal network ls shows, or its ID; without a
    /// value, this machine. Repeatable.
    #[arg(
        long = "machine",
        value_name = "MACHINE",
        num_args = 0..=1,
        default_missing_value = "",
        conflicts_with_all = ["space", "ItemSpace", "all"],
        requires = "discard_agent"
    )]
    pub machines: Vec<MachineSelector>,
    #[command(flatten)]
    pub import: ImportArgs,
    /// Open each removed space or each package's top space below this space.
    /// Use 0 for the top level. Spaces below the top space keep their parents.
    #[arg(long, value_name = "SPACE", conflicts_with_all = ["checkpoint", "discard_agent"])]
    pub parent: Option<SpaceSelector>,
    /// Default to the worktree containing the current directory.
    /// Return the workspace to this checkpoint after keeping its current state in a new
    /// one; without a number, pick one of its checkpoints or list them.
    #[arg(
        long,
        value_name = "N",
        num_args = 0..=1,
        conflicts_with_all = ["discard_agent", "no_resume", "now", "focus", "permissions"]
    )]
    pub checkpoint: Option<Option<CheckpointNumber>>,
    /// Discard the stopped agent, last sessions, stopped commands and failed launch of the
    /// space instead, which leaves its files, branch and worktree as they are.
    #[arg(long, conflicts_with_all = ["no_resume", "now", "focus", "permissions"])]
    pub discard_agent: bool,
    /// Select a stopped execution to discard when the space has several records.
    #[arg(long, requires = "discard_agent", conflicts_with_all = ["all", "machines"])]
    pub execution: Option<ExecutionId>,
    /// Reopen the spaces, or those --from reads, leaving their agents saved for a later shoal
    /// resume.
    #[arg(long, conflicts_with_all = ["now", "focus", "permissions"])]
    pub no_resume: bool,
    /// Start the agents at once regardless of the agent limits, where
    /// each agent stopped or in the background.
    #[arg(long)]
    pub now: bool,
    /// Resume the one agent in this terminal at once, regardless of the
    /// agent limits.
    #[arg(short = 'f', long)]
    pub focus: bool,
    /// Set a permission of the resumed agents, as shoal resume does.
    #[arg(
        long = "permission",
        value_name = "KEY=VALUE",
        value_parser = permission_assignment
    )]
    pub permissions: Vec<crate::config::permissions::PermissionChange>,
}

#[derive(Debug, Args)]
pub struct RestartArgs {
    #[command(flatten)]
    pub targets: SpaceTargetArgs,
    /// Restart only agents of this name, such as claude.
    #[arg(short = 'a', long, value_parser = AgentParser)]
    pub agent: Option<Agent>,
    /// Interrupt the turn under way instead of waiting for it to end.
    #[arg(long)]
    pub now: bool,
    /// Start a new session, without the conversation so far. The space keeps
    /// everything else, such as its links, threads and pending alerts.
    #[arg(long, conflicts_with = "in_place")]
    pub fresh: bool,
    /// Give the restarted agent this task instead of having it continue an
    /// interrupted turn. Use - to read the task from standard input.
    #[arg(long, value_name = "TEXT")]
    pub prompt: Option<String>,
    /// Restart one agent at a time, in turn with the other sequential
    /// restarts, 10 seconds apart.
    #[arg(long)]
    pub sequential: bool,
    /// Restart each agent in the terminal it runs in.
    #[arg(long)]
    pub in_place: bool,
    /// Set a permission of the restarted agents, as KEY=VALUE such as
    /// push=direct, whatever their mode allows; KEY=mode drops the value
    /// given before, and keys left out keep theirs. Repeatable. A
    /// space's agent gives only what it holds itself.
    #[arg(
        long = "permission",
        value_name = "KEY=VALUE",
        value_parser = permission_assignment
    )]
    pub permissions: Vec<crate::config::permissions::PermissionChange>,
    /// Drop the restarts the daemon keeps for later, with their
    /// permissions, instead of restarting.
    #[arg(
        long,
        conflicts_with_all = ["agent", "now", "fresh", "prompt", "sequential", "in_place", "permissions"]
    )]
    pub cancel: bool,
}

#[derive(Debug, Args)]
pub struct PauseArgs {
    /// Pause this joined machine instead, by the number or name shoal network ls shows, or its ID;
    /// without a value, this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<MachineSelector>,
}

#[derive(Debug, Args)]
pub struct UnpauseArgs {
    /// Unpause this joined machine instead, by the number or name shoal network ls shows, or its ID;
    /// without a value, this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<MachineSelector>,
}

#[derive(Debug, Args)]
pub struct QueueArgs {
    /// List only work queued on this machine, excluding the hub pool.
    /// Give its number, name or ID. Omit the value for this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
    #[command(subcommand)]
    pub command: Option<QueueCommand>,
    /// List only this registered repository's entries.
    #[arg(short = 'r', long = "repo")]
    pub repository: Option<String>,
    /// Print the list instead of opening the picker, as filters and JSON do.
    #[arg(short = 'p', long)]
    pub print: bool,
}

#[derive(Debug, Args)]
pub struct AttachArgs {
    /// Space, by number, ID or issue or PR URL; `-` for the one whose
    /// session this terminal last detached from.
    #[arg(id = "workspace", value_name = "TARGET")]
    pub target: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Session to attach when the workspace has several.
    #[arg(long)]
    pub session: Option<String>,
    /// What an earlier release viewed on another machine, as JSON, which the
    /// installed release views again after an update.
    #[arg(long, hide = true, value_parser = viewed_again, conflicts_with_all = ["workspace", "ItemSpace", "session"])]
    pub resume: Option<ViewedAgain>,
}

/// A view of another machine that an update interrupted, which the installed
/// release takes up without choosing again.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ViewedAgain {
    pub space: shoal_ids::space_ids::SpaceId,
    pub machine: String,
    pub view: View,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    Session {
        place: crate::sessions::Origin,
    },
    /// The session of the agent the start of `entry` starts.
    Started {
        entry: Box<crate::model::QueueEntry>,
    },
    Demo {
        name: String,
    },
    /// The conversation of an agent served over ACP, which an attach shows
    /// anew.
    Conversation,
}

fn viewed_again(json: &str) -> Result<ViewedAgain, String> {
    serde_json::from_str(json).map_err(|error| error.to_string())
}

#[derive(Debug, Args)]
pub struct CaffeinateArgs {
    /// The keep_awake level to put in effect; omit it to choose one.
    pub level: Option<shoal_protocol::keep_awake::KeepAwake>,
    /// Caffeinate this joined machine instead, by the number or name shoal network ls shows, or
    /// its ID; without a value, this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<MachineSelector>,
    #[command(flatten)]
    pub lasts: CaffeineArgs,
}

#[derive(Debug, Args)]
#[group(id = "lasts", multiple = false)]
pub struct CaffeineArgs {
    /// Last this long, such as 2h or 1h30m.
    #[arg(long = "for", value_name = "DURATION")]
    pub after: Option<shoal_core::span::Span>,
    /// Last until the local clock next shows this time, HH:MM.
    #[arg(long, value_name = "HH:MM")]
    pub until: Option<shoal_core::triggers::timer::ClockTime>,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum TriggerCommand {
    /// List the triggers with their source, whether they are paused, their
    /// next firing and their last run's outcome and space.
    Ls(TriggerLsArgs),
    /// Pause a trigger: its source fires it no more, and a run it queued
    /// waits, until resumed, through config edits and restarts.
    Pause(TriggerPauseArgs),
    /// Resume a paused trigger, counting its times from now, so the times
    /// it missed while paused never run.
    Resume(TriggerResumeArgs),
    /// Fire a trigger now, through its filter, templates, key and overlap,
    /// and print its run's outcome, or the filter condition that dropped it.
    Run(TriggerRunArgs),
}

#[derive(Debug, Args)]
pub struct TriggerLsArgs {
    /// A registered repository other than the one this runs in.
    #[arg(short = 'r', long = "repo")]
    pub repository: Option<String>,
}

#[derive(Debug, Args)]
pub struct TriggerPauseArgs {
    pub name: String,
    /// A registered repository other than the one this runs in.
    #[arg(short = 'r', long = "repo")]
    pub repository: Option<String>,
}

#[derive(Debug, Args)]
pub struct TriggerResumeArgs {
    pub name: String,
    /// A registered repository other than the one this runs in.
    #[arg(short = 'r', long = "repo")]
    pub repository: Option<String>,
}

#[derive(Debug, Args)]
pub struct TriggerRunArgs {
    pub name: String,
    /// A registered repository other than the one this runs in.
    #[arg(short = 'r', long = "repo")]
    pub repository: Option<String>,
    /// The body of the sample request a webhook trigger fires with,
    /// whose signature is not checked; an empty one without it.
    #[arg(long, value_name = "FILE")]
    pub payload: Option<std::path::PathBuf>,
    /// A header of the sample request; repeatable.
    #[arg(long = "header", value_name = "NAME=VALUE")]
    pub headers: Vec<String>,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum QueueCommand {
    /// Start a waiting entry now, regardless of the agent limits.
    Start(QueueStartArgs),
    /// Cancel a waiting entry; a cancelled restore leaves its agent stopped.
    Cancel(QueueCancelArgs),
}

#[derive(Debug, Args)]
pub struct QueueStartArgs {
    /// Entry by its space's number or ID, as the listing shows it, or by
    /// its own ID; omit to choose one.
    pub entry: Option<String>,
    /// Attach this terminal to the agent's session once it has one, as
    /// shoal attach does.
    #[arg(long)]
    pub attach: bool,
    /// For a start or CI job that waits in the hub's pool, the machine that
    /// starts it, by the number or name shoal network ls shows, or its ID;
    /// without a value, this machine. Left out, the hub's placement picks
    /// one.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
}

#[derive(Debug, Args)]
pub struct QueueCancelArgs {
    /// Entry by its space's number or ID, as the listing shows it, or by
    /// its own ID; omit to choose one.
    pub entry: Option<String>,
}

// `shoal demo` without a subcommand, which prints the group's help. A doc
// comment here would replace the command's description.
#[derive(Debug, Args)]
pub struct DemoHelpArgs {}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum DemoCommand {
    /// Start a demo and tell the user how to open it; replaces a running
    /// demo of the same name.
    Start(DemoStartArgs),
    /// Open a running demo; opening never starts or restarts it.
    Open(DemoOpenArgs),
    /// Stop a demo, or every demo of the workspace.
    Stop(DemoStopArgs),
    /// List configured and running demos.
    Ls(DemoLsArgs),
    /// Print what a running demo shows.
    Screen(DemoScreenArgs),
    /// Type text into a running demo, such as $'q' or $'\r' for Enter.
    Send(DemoSendArgs),
}

#[derive(Debug, Args)]
pub struct DemoStartArgs {
    /// A configured demo, or the name for the command after `--`;
    /// defaults to the only configured demo, or `demo` for a command.
    pub name: Option<String>,
    /// How the demo reaches the user, replacing the configured preset.
    #[arg(long, value_enum)]
    pub preset: Option<shoal_protocol::demos::Preset>,
    /// A web demo's URL scheme, replacing the configured one; http by default.
    #[arg(long, value_enum)]
    pub scheme: Option<shoal_protocol::demos::Scheme>,
    /// Open the demo once it runs, as shoal demo open does.
    #[arg(long)]
    pub open: bool,
    /// Shell command that opening the demo runs instead, replacing the
    /// configured open command.
    #[arg(long, value_name = "COMMAND")]
    pub opener: Option<String>,
    /// Port to reserve before the demo starts; repeat for more.
    #[arg(long = "port", value_name = "NAME")]
    pub ports: Vec<String>,
    /// Wait for a simulator when every one is busy.
    #[arg(long)]
    pub queue: bool,
    /// Workspace to use; defaults to the current workspace or picker.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// The launch ID of a start that an update handed over, which the
    /// installed release sends again.
    #[arg(long, hide = true)]
    pub launch: Option<String>,
    /// The command to run instead of the configured one.
    #[arg(last = true)]
    pub command: Vec<OsString>,
}

#[derive(Debug, Args)]
pub struct DemoOpenArgs {
    /// Demo to open; without one, pick from the running demos.
    pub name: Option<String>,
    /// Workspace whose demos to offer; defaults to the current workspace,
    /// otherwise every workspace.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct DemoStopArgs {
    pub name: Option<String>,
    /// Workspace to use; defaults to the current workspace or picker.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct DemoLsArgs {
    /// Workspace to list; defaults to the current workspace, otherwise
    /// the running demos of every workspace.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct DemoScreenArgs {
    pub name: String,
    /// Lines to print from the end.
    #[arg(long, default_value_t = 50)]
    pub lines: usize,
    /// Workspace to use; defaults to the current workspace or picker.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct DemoSendArgs {
    pub name: String,
    pub keys: String,
    /// Workspace to use; defaults to the current workspace or picker.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct ImportArgs {
    /// A file shoal move wrote, a directory of them, or - for standard input; repeatable.
    #[arg(
        long,
        value_name = "FILE",
        conflicts_with_all = ["space", "ItemSpace", "all", "checkpoint", "execution", "discard_agent", "now", "focus", "permissions"]
    )]
    pub from: Vec<PathBuf>,
    /// Repository to restore into, when it does not share the written repository's origin.
    #[arg(short = 'r', long = "repo", requires = "from")]
    pub repository: Option<String>,
    /// Continue every agent's session, such as one whose files were copied by hand; refused for
    /// a copy, whose agents start from forks.
    #[arg(long, requires = "from", conflicts_with = "new_sessions")]
    pub keep_sessions: bool,
    /// Start new sessions even on the machine that wrote the file.
    #[arg(long, requires = "from", conflicts_with = "keep_sessions")]
    pub new_sessions: bool,
}

impl ImportArgs {
    /// Whether the agents keep their sessions; `None` keeps those on the
    /// machine that wrote the file or whose files it carries.
    pub fn sessions(&self) -> Option<bool> {
        match (self.keep_sessions, self.new_sessions) {
            (true, _) => Some(true),
            (_, true) => Some(false),
            _ => None,
        }
    }
}
