//! Arguments of commands agents and the user coordinate with: alerts, threads and completion.
use std::path::PathBuf;

use clap::{Args, Subcommand};

use crate::cli::args::space_arg::SpaceArg;

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum CoordinationCommand {
    /// Send an alert: up to your coordinator, or else the user; with
    /// --space down to a space's agent, or with --all or --repo to every
    /// agent below. From the user's terminal it picks the space. With a
    /// thread's number first, post in that thread instead. With --in-chat,
    /// your turn's final message is the text.
    Send(SendArgs),
    /// Open, forward, resolve or list threads: conversations between a
    /// space or the user and the space or user it asks.
    Thread {
        #[command(subcommand)]
        command: crate::cli::args::threads::ThreadCommand,
    },
    /// List your space's latest edits, numbered, each with who made it
    /// and its thread, or say who made edits.
    ///
    /// Shoal records what your agent's tools change as edits; claim the
    /// edits it could not tell were yours and unclaim those you did not make.
    #[command(args_conflicts_with_subcommands = true)]
    Edits(EditsArgs),
    /// List, withdraw or clear alerts.
    Alert {
        #[command(subcommand)]
        command: AlertCommand,
    },
    /// List, add or delete the files attached to a space, a workspace or
    /// chat: sent to its agents with a message, added, or handed back with
    /// done.
    #[command(args_conflicts_with_subcommands = true)]
    Files(FilesArgs),
    /// Show or set where a space's agent is in its work: a status line and
    /// the steps of its plan.
    ///
    /// Claude Code's and Codex's plan tools set the steps through Shoal's
    /// hooks; other agents set them with --steps.
    Progress(ProgressArgs),
    /// Put a space's agent to sleep from the end of its turn until its next
    /// turn starts; --for and --until also set a timer that wakes it.
    ///
    /// Shoal does not wake a sleeping agent for having stayed idle; it stops
    /// an idle agent once the user is away from it, saving it to come back
    /// on its own. Updates, messages, the user and its timer still wake it.
    Sleep(SleepArgs),
    /// Set a space's priority, which ranks its queued work ahead of
    /// everything else.
    ///
    /// Work that the space waits on takes it too. A space's agent gives
    /// at most its own space's priority.
    Priority(PriorityArgs),
    /// Mark the assignment finished; by default stop tracked commands and clean up safely.
    ///
    /// A chat records that its work is finished and keeps running.
    Done(DoneArgs),
}

#[derive(Debug, Args)]
pub struct SendArgs {
    /// The text, such as "Stop the dev server before running tests",
    /// after a thread to post there, such as s3/t2 or t2 for one
    /// of your own space. A single argument without --body-file, or an
    /// option only posts take, is an alert's text.
    #[arg(value_name = "[THREAD] TEXT", num_args = 0..=2)]
    pub args: Vec<String>,
    /// Read the text from a file, such as multi-line instructions.
    #[arg(long, value_name = "PATH")]
    pub body_file: Option<PathBuf>,
    /// Send your turn's final message once the turn ends instead: as a
    /// post in the thread named first, which a prompt in your
    /// conversation answers, or else as the alert. A prompt the user
    /// submits during the turn drops it.
    #[arg(long, conflicts_with_all = ["body_file", "code", "edits", "ui", "choices", "action", "wait", "resume"])]
    pub in_chat: bool,
    /// Attach a file, such as a screenshot or log, as PATH or
    /// PATH#TITLE, which Shoal copies where the recipient can read it;
    /// repeat for more.
    #[arg(long = "attach", value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
    pub attach: Vec<String>,
    /// Space, a workspace or chat, whose agent receives it.
    #[arg(short = 's', long, conflicts_with_all = ["all", "repository", "PostArgs"])]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Send to every agent of the workspaces and chats your scope
    /// reaches, such as to tell them the network works again: running
    /// ones now, and stopped, queued or restoring ones when they next
    /// run.
    #[arg(short = 'A', long, conflicts_with_all = ["repository", "PostArgs", "ItemSpace"])]
    pub all: bool,
    /// Send to every agent of this repository's workspaces and chats,
    /// such as to have them rebase onto a fix on its default branch;
    /// without a value, the current repository, else a picker. Put the
    /// text before a --repo without a value.
    #[arg(
        short = 'r',
        long = "repo",
        num_args = 0..=1,
        value_name = "REPOSITORY",
        conflicts_with_all = ["PostArgs", "ItemSpace"]
    )]
    pub repository: Option<Option<String>>,
    #[command(flatten)]
    pub post: Box<crate::cli::args::threads::PostArgs>,
}

#[derive(Debug, Args)]
pub struct EditsArgs {
    #[command(subcommand)]
    pub command: Option<EditCommand>,
    /// List this thread's edits instead, such as 3.4.
    #[arg(long, conflicts_with = "ItemSpace")]
    pub thread: Option<shoal_protocol::threads::ThreadNumber>,
    /// Space, a workspace, whose edits to list; defaults to your own.
    #[arg(short = 's', long, conflicts_with = "thread")]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct FilesArgs {
    #[command(subcommand)]
    pub command: Option<FilesCommand>,
    /// Space, a workspace or chat; defaults to the current workspace or
    /// chat, or a picker.
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Print only the paths of this machine's copies, one per line,
    /// fetching first the files another machine keeps.
    #[arg(long)]
    pub path: bool,
    /// Print the list instead of opening the picker on a terminal.
    #[arg(short = 'p', long, conflicts_with = "path")]
    pub print: bool,
}

#[derive(Debug, Args)]
pub struct ProgressArgs {
    /// The status line, such as "Reproduced; the cause is the query
    /// limit"; "" clears it. Omit it and --steps to show the progress.
    pub status: Option<String>,
    /// Replace the steps with a markdown task list read from stdin, one
    /// `- [ ] name` or `- [x] name` per line; empty input clears them.
    #[arg(long)]
    pub steps: bool,
    /// Record what blocks the space, or with --step one step: an issue, PR
    /// or CI run by its selector, such as i42, or URL, or a space, such as
    /// s12.
    #[arg(
        long,
        value_name = "BLOCKER",
        requires = "reason",
        conflicts_with_all = ["status", "steps", "remove_blocker"]
    )]
    pub add_blocker: Option<String>,
    /// Why --add-blocker blocks, in one line.
    #[arg(long, requires = "add_blocker")]
    pub reason: Option<String>,
    /// The assigned issue, by number or URL, that an issue or PR blocker
    /// holds back, whose dependency records it; a space with several
    /// assigned issues needs it.
    #[arg(short = 'i', long, requires = "add_blocker", value_parser = super::issue_input)]
    pub issue: Option<crate::forge::items::reference::ItemInput>,
    /// Remove a blocker of the space, or with --step of one step.
    #[arg(long, value_name = "BLOCKER", conflicts_with_all = ["status", "steps"])]
    pub remove_blocker: Option<String>,
    /// The step a blocker blocks, numbered as shoal progress shows them.
    #[arg(long, value_name = "NUMBER")]
    pub step: Option<shoal_protocol::progress::StepNumber>,
    /// Space, a workspace or chat; defaults to the current workspace or
    /// chat, or a picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
}

#[derive(Debug, Args)]
pub struct SleepArgs {
    /// Space, a workspace or chat; defaults to the current workspace or
    /// chat, or a picker.
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Put the agent back to sleep after every turn until --undo.
    #[arg(long, conflicts_with = "undo")]
    pub permanent: bool,
    /// End either kind of sleep, cancel the timer and wake the agent if
    /// it stopped.
    #[arg(long)]
    pub undo: bool,
    #[command(flatten)]
    pub timer: SleepTimerArgs,
    /// What the agent receives when its timer fires, such as "Check
    /// whether CI finished"; without it, only that the timer fired.
    #[arg(last = true, value_name = "MESSAGE", requires = "timer")]
    pub message: Vec<String>,
}

#[derive(Debug, Args)]
pub struct PriorityArgs {
    /// low (25), normal (50, the default), urgent (75), or a number
    /// from 0 to 100; higher goes first.
    pub priority: shoal_protocol::priority::Priority,
    /// Space, a workspace or chat; defaults to the current workspace or
    /// chat, or a picker.
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Set every space below it too, on every machine, within your scope.
    #[arg(long)]
    pub recursive: bool,
}

#[derive(Debug, Args)]
pub struct DoneArgs {
    /// Space, a workspace or chat, whose work is finished; defaults to
    /// the current workspace or chat, or a picker.
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Request cleanup even when [cleanup.done] enabled is false; preserve dirty or unpushed work.
    #[arg(long, conflicts_with = "undo")]
    pub cleanup: bool,
    /// Another branch has this work under new commits, such as after a
    /// cherry-pick or an edited rebase; unpushed commits no longer keep
    /// the workspace.
    #[arg(long, conflicts_with = "undo")]
    pub integrated: bool,
    /// Withdraw a recorded completion without keeping the workspace.
    #[arg(long)]
    pub undo: bool,
    /// Leave the workspace's demos running until cleanup removes it.
    #[arg(long, conflicts_with = "undo")]
    pub keep_demos: bool,
    /// Hand back a file, such as a report, as PATH or PATH#TITLE; repeat
    /// for more. shoal files lists it, after cleanup too.
    #[arg(long, value_name = "FILE", value_hint = clap::ValueHint::FilePath, conflicts_with = "undo")]
    pub attach: Vec<String>,
    /// State what the work found in one line of at most 512 bytes; the
    /// completion notice ends with it. Put longer findings in a file
    /// handed back with --attach.
    #[arg(long, value_name = "TEXT", conflicts_with = "undo")]
    pub summary: Option<String>,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum FilesCommand {
    /// Attach copies of files to a space without a message; its agents can
    /// read them.
    Add(FilesAddArgs),
    /// Write copies of a space's attached files that you own, read from the
    /// machine that keeps each.
    Cp(FilesCpArgs),
    /// Delete the attached files of a space; asks first when an agent or
    /// command runs there.
    Rm(FilesRmArgs),
}

#[derive(Debug, Args)]
pub struct FilesAddArgs {
    /// Files to attach, as PATH or PATH#TITLE; with --from, the names of
    /// that space's files to add.
    #[arg(required_unless_present = "from", value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
    pub files: Vec<String>,
    /// Space, a workspace or chat, whose files to add, wherever they are
    /// kept; a removed space by its ID. Without FILE or --id, adds them all.
    #[arg(long, value_name = "SPACE")]
    pub from: Option<SpaceArg>,
    /// With --from, also add the file of this record number, as --json
    /// lists it as `id`.
    #[arg(long = "id", value_name = "ID", requires = "from")]
    pub ids: Vec<i64>,
    /// Space, a workspace or chat, to use; defaults to the current workspace
    /// or chat, or a picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct FilesCpArgs {
    /// Space, a workspace or chat, whose files to copy; a removed space by
    /// its ID.
    pub space: SpaceArg,
    /// Copy only the files of these names; omit them and --id to copy them
    /// all.
    #[arg(value_name = "FILE")]
    pub files: Vec<String>,
    /// Copy the file of this record number, as --json lists it as `id`.
    #[arg(long = "id", value_name = "ID")]
    pub ids: Vec<i64>,
    /// Directory to write the copies in; defaults to the current directory.
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
    /// Overwrite files that exist there.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct FilesRmArgs {
    /// Delete only the files with these names; omit to delete them all.
    #[arg(value_name = "FILE")]
    pub files: Vec<String>,
    /// Space, a workspace or chat, to use; defaults to the current workspace
    /// or chat, or a picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Delete the files of every workspace without a running agent or
    /// command, and of every removed space.
    #[arg(short = 'A', long, conflicts_with_all = ["space", "ItemSpace", "files"])]
    pub all: bool,
    #[command(flatten)]
    pub confirmation: crate::cli::args::ConfirmationArgs,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum AlertCommand {
    /// Show alerts for you: in a picker on a terminal, else as a list.
    /// Showing them marks them read.
    List(AlertListArgs),
    /// Withdraw an alert you sent before its recipient reads it.
    Withdraw(AlertWithdrawArgs),
    /// Delete the user's alerts, including unread ones.
    Clear(AlertClearArgs),
}

#[derive(Debug, Args)]
pub struct AlertWithdrawArgs {
    /// Alert, such as a7, as shoal send printed it.
    #[arg(value_parser = shoal_protocol::alerts::parse_number)]
    pub id: i64,
    /// Space, a workspace or chat, the alert went to; finds it on the
    /// machine that has that space.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct AlertClearArgs {}

#[derive(Debug, Args)]
pub struct AlertListArgs {
    /// Space, a workspace or chat, whose agent's alerts to show; defaults
    /// to your own space, or the user's alerts from the user's terminal.
    #[arg(short = 's', long, conflicts_with = "all")]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Show the alerts of every recipient you may read: the user and each
    /// space your scope reaches.
    #[arg(short = 'A', long, conflicts_with = "ItemSpace")]
    pub all: bool,
    /// Show only unread alerts, oldest first.
    #[arg(short = 'u', long)]
    pub unread: bool,
    /// Keep printing the user's new alerts as Shoal records them.
    #[arg(long, conflicts_with_all = ["space", "ItemSpace", "all", "print"])]
    pub follow: bool,
    /// Show alerts without marking them read.
    #[arg(long)]
    pub keep_unread: bool,
    /// Print the list instead of opening the picker on a terminal.
    #[arg(short = 'p', long)]
    pub print: bool,
    /// Continue following past where an earlier follow stopped, as the
    /// installed release does after an upgrade restarted the daemon.
    #[arg(long, hide = true, requires = "follow")]
    pub resume: Option<shoal_protocol::alerts::AlertCursor>,
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=200))]
    pub limit: u32,
}

#[derive(Debug, Args)]
#[group(id = "timer", multiple = false, conflicts_with = "undo")]
pub struct SleepTimerArgs {
    /// Wake the agent after this long, such as 20m or 1h30m.
    #[arg(long = "for", value_name = "DURATION")]
    pub after: Option<shoal_core::span::Span>,
    /// Wake the agent when the local clock next shows this time, HH:MM.
    #[arg(long, value_name = "HH:MM")]
    pub until: Option<shoal_core::triggers::timer::ClockTime>,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum EditCommand {
    /// Say you made these edits, and with --thread which thread they are
    /// for.
    Claim(EditsClaimArgs),
    /// Say you did not make these edits, which takes them out of their
    /// thread.
    Unclaim(EditsUnclaimArgs),
}

#[derive(Debug, Args)]
pub struct EditsClaimArgs {
    /// Edit numbers, as shoal edits lists them, such as 12, or 3.12
    /// for edit 12 of space 3.
    #[arg(required = true)]
    pub edits: Vec<shoal_protocol::edits::EditNumber>,
    /// Thread they are for, such as s3/t4, out of any other.
    #[arg(long)]
    pub thread: Option<shoal_protocol::threads::ThreadNumber>,
    /// Space whose edits bare numbers name; defaults to your own.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct EditsUnclaimArgs {
    /// Edit numbers, as shoal edits lists them.
    #[arg(required = true)]
    pub edits: Vec<shoal_protocol::edits::EditNumber>,
    /// Space whose edits bare numbers name; defaults to your own.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}
