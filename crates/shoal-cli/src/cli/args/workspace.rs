use std::{ffi::OsString, path::PathBuf};

use clap::{Args, Subcommand};

use crate::cli::args::space_arg::SpaceArg;

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum WorkspaceCommand {
    /// Enter a workspace, a worktree as w12, or a repository's checkout as r3, or use - for the
    /// worktree your last cd left.
    ///
    /// r enters the checkout of your space's repository. Run by a space's agent, a worktree or
    /// its repository's checkout moves the space there once the agent's turn ends, and the agent
    /// continues there from a fork of its session; - moves it back to where it worked before.
    /// Omit the target to pick among the worktrees your spaces have access to, even inside a
    /// workspace.
    Cd(CdArgs),
    /// Open a shell in a workspace's worktree from Home, your session on Shoal's Rex server.
    ///
    /// Shows the workspace's shell already open from Home, else opens a window there. Needs
    /// terminal.default_host = "rex". Removing the workspace closes the shell; `shoal cd`
    /// enters the worktree in this terminal instead.
    Home(HomeArgs),
    /// Open a workspace in an editor.
    ///
    /// Runs the configured `edit` command, otherwise `$VISUAL` or `$EDITOR` with the workspace path.
    /// Without a workspace outside a worktree, pick a worktree by the spaces with access to it.
    Edit(EditArgs),
    /// Run or retry workspace setup and the post-setup hook.
    ///
    /// Creates the worktree first when creating it failed. The agent waiting for a failed setup
    /// starts as the agent queue admits it once setup succeeds. A worktree, as w12, is set up as a
    /// space that writes it, yours when it does.
    Setup(SetupArgs),
    /// Update a workspace from its source if it has no changes of its own.
    ///
    /// A branch workspace fast-forwards to its upstream, else to the branch
    /// it builds on: its base workspace's, else the default branch, synced
    /// first. A workspace at a commit made for a PR or a branch moves to its
    /// head or tip; one at a tag or bare commit is up to date. A copy of a
    /// live workspace takes its source's files again and reruns setup.
    /// Commits the target lacks and uncommitted changes refuse it. Without a
    /// workspace, refreshes the one this runs in, else offers a picker.
    Refresh(RefreshArgs),
    /// Save HEAD and unsaved files in a checkpoint.
    Checkpoint(CheckpointArgs),
    /// Manage worktrees, which spaces work in or have access to.
    Worktree {
        #[command(subcommand)]
        command: WorktreeCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum WorktreeCommand {
    /// Add a worktree for your space: on a new branch, from a copy with
    /// --copy, at a commit with --at, or a linked worktree it adopts with
    /// --adopt.
    ///
    /// The worktree's setup runs before the command returns. A space that
    /// works in a worktree writes and holds the new one, and its agent goes
    /// on working where it does, as space 0 does from your terminal. The
    /// agent of a space without a worktree restarts in the new one after
    /// its turn, and works there.
    Add(Box<WorktreeAddArgs>),
    /// Remove a worktree for every space with access to it.
    ///
    /// A checkpoint keeps its HEAD and unsaved files first, and its branch
    /// stays. The agent that works there carries on in the repository's
    /// checkout once its turn ends. Without a worktree, removes the one
    /// containing the current directory, which a terminal confirms, else
    /// offers a picker.
    Rm(WorktreeRmArgs),
    /// Give a space read access to a worktree, without a hold unless
    /// --hold.
    ///
    /// The space keeps its own working directory, and its agent tool gets
    /// the worktree's directory once its agent starts again. For a worktree
    /// the space has access to, changes that access. Without a worktree,
    /// takes the one containing the current directory, which a terminal
    /// confirms, else offers a picker.
    Read(WorktreeReadArgs),
    /// Give a space write access to a worktree, with a hold unless
    /// --no-hold.
    ///
    /// A hold keeps the worktree from cleanup. For a worktree the space has
    /// access to, changes that access. Without a worktree, takes the one
    /// containing the current directory, which a terminal confirms, else
    /// offers a picker.
    Write(WorktreeWriteArgs),
    /// End a space's access to a worktree and its hold.
    ///
    /// A worktree that no other space works in or holds goes for every
    /// space, as `shoal worktree rm` removes it. Without a worktree, takes
    /// the one containing the current directory, which a terminal confirms,
    /// else offers a picker.
    Release(WorktreeReleaseArgs),
    /// List this machine's worktrees with each space's access and hold.
    Ls(WorktreeLsArgs),
}

#[derive(Debug, Args)]
pub struct WorktreeReadArgs {
    /// The worktree, by number, as w12.
    pub worktree: Option<shoal_protocol::model::WorktreeSelector>,
    /// Hold the worktree as well, which keeps it from cleanup.
    #[arg(long)]
    pub hold: bool,
    /// Why the space holds the worktree, which `shoal worktree ls` shows.
    #[arg(long, requires = "hold")]
    pub reason: Option<String>,
    /// The space, by number or ID; defaults to the current space.
    #[arg(short = 's', long)]
    pub space: Option<shoal_protocol::space_names::SpaceSelector>,
}

#[derive(Debug, Args)]
pub struct WorktreeWriteArgs {
    /// The worktree, by number, as w12.
    pub worktree: Option<shoal_protocol::model::WorktreeSelector>,
    /// Leave the hold out, so the worktree may go while the space writes it.
    #[arg(long)]
    pub no_hold: bool,
    /// Why the space holds the worktree, which `shoal worktree ls` shows.
    #[arg(long, conflicts_with = "no_hold")]
    pub reason: Option<String>,
    /// The space, by number or ID; defaults to the current space.
    #[arg(short = 's', long)]
    pub space: Option<shoal_protocol::space_names::SpaceSelector>,
}

#[derive(Debug, Args)]
pub struct WorktreeReleaseArgs {
    /// The worktree, by number, as w12.
    pub worktree: Option<shoal_protocol::model::WorktreeSelector>,
    /// The space, by number or ID; defaults to the current space.
    #[arg(short = 's', long)]
    pub space: Option<shoal_protocol::space_names::SpaceSelector>,
}

#[derive(Debug, Args)]
pub struct WorktreeLsArgs {}

#[derive(Debug, Default, Args)]
pub struct WorktreeAddArgs {
    /// Git branch name; without one, --issue names it, else the space's
    /// linked issue.
    pub branch: Option<String>,
    /// A forge issue, by number or URL, which names the branch and which
    /// the space links and claims.
    #[arg(short = 'i', long, value_parser = super::issue_input)]
    pub issue: Option<crate::forge::items::reference::ItemInput>,
    /// Starting Git ref of the new branch, or a space whose branch it starts
    /// from; defaults to the --base the space was started with, else the
    /// repository's default branch.
    #[arg(long, value_name = "REF|SPACE")]
    pub base: Option<String>,
    /// Check out this Git ref, a branch, tag or commit, with no branch of
    /// its own, for comparisons and research.
    #[arg(
        long,
        value_name = "REF",
        conflicts_with_all = ["branch", "issue", "base", "copy", "checkpoint"]
    )]
    pub at: Option<String>,
    /// Start from a copy of this workspace's current files, uncommitted and
    /// untracked ones included, or of those of the linked worktree at this
    /// path, which Shoal does not own; without a value, the current
    /// workspace, else a picker.
    #[arg(
        long,
        num_args = 0..=1,
        value_name = "SPACE|PATH",
        value_parser = copied_from,
        conflicts_with = "base"
    )]
    pub copy: Option<Option<CopiedFrom>>,
    /// Start from this checkpoint of the --copy workspace, live or removed,
    /// instead of its current files; shoal restore <workspace> --checkpoint
    /// lists them.
    #[arg(long, value_name = "NUMBER", conflicts_with = "base")]
    pub checkpoint: Option<shoal_ids::checkpoint_numbers::CheckpointNumber>,
    /// Take over the linked worktree at this path in place, keeping its
    /// branch, files and Git settings and skipping setup. A recorded
    /// worktree whose ownership Shoal cannot verify is reclaimed instead.
    #[arg(
        long,
        value_name = "PATH",
        conflicts_with_all = ["branch", "issue", "base", "at", "copy", "checkpoint", "path", "git_profile"]
    )]
    pub adopt: Option<std::path::PathBuf>,
    /// Create the worktree at this new directory instead of the
    /// repository's default.
    #[arg(long)]
    pub path: Option<std::path::PathBuf>,
    /// Apply this named Git profile to the worktree instead of the
    /// repository's default.
    #[arg(long)]
    pub git_profile: Option<String>,
    /// Skip setup.command, hooks.pre_setup, setup.copy_ignored and
    /// hooks.post_setup; `shoal setup w12` runs the setup later.
    #[arg(long)]
    pub skip_setup: bool,
    /// Assign the issue even while another space works it.
    #[arg(short = 'y', long)]
    pub yes: bool,
    /// The space that adds it; defaults to your own, which is space 0 in
    /// your terminal.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    /// The repository of the new worktree, by name, number or path, for a
    /// space without a repository of its own, such as space 0; defaults to
    /// the one the current directory is in.
    #[arg(short = 'r', long, value_name = "REPOSITORY")]
    pub repo: Option<String>,
}

/// What `worktree add --copy` copies.
#[derive(Debug, Clone)]
pub enum CopiedFrom {
    Space(shoal_protocol::space_names::SpaceSelector),
    /// A linked worktree, named by a path: a value with a `/`, or one that
    /// starts with `.` or `~`.
    Path(PathBuf),
}

fn copied_from(input: &str) -> Result<CopiedFrom, String> {
    if input.contains('/') || input.starts_with(['.', '~']) {
        return Ok(CopiedFrom::Path(input.into()));
    }
    let space = input
        .parse()
        .map_err(|error: anyhow::Error| error.to_string())?;
    Ok(CopiedFrom::Space(space))
}

#[derive(Debug, Args)]
pub struct WorktreeRmArgs {
    /// The worktree, by number, as w12.
    pub worktree: Option<shoal_protocol::model::WorktreeSelector>,
}

#[derive(Debug, Args)]
pub struct CdArgs {
    pub workspace: Option<CdTarget>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

/// What `shoal cd` enters: a worktree as w12, a repository's checkout as r3,
/// that of the caller's space's repository as r, where it was before as -,
/// or a space.
#[derive(Debug, Clone)]
pub enum CdTarget {
    Worktree(shoal_protocol::model::WorktreeSelector),
    Checkout(Option<String>),
    Previous,
    Space(SpaceArg),
}

impl CdTarget {
    fn parse(text: &str) -> anyhow::Result<Self> {
        let number = shoal_protocol::model::WorktreeSelector::Number;
        if let Some(parsed) = super::worktree_number(text) {
            return parsed.map(|parsed| Self::Worktree(number(parsed)));
        }
        if text == "-" {
            return Ok(Self::Previous);
        }
        match text.strip_prefix('r') {
            Some("") => Ok(Self::Checkout(None)),
            Some(digits) if digits.bytes().all(|byte| byte.is_ascii_digit()) => {
                Ok(Self::Checkout(Some(text.to_owned())))
            }
            _ => SpaceArg::parse(text).map(Self::Space),
        }
    }
}

impl clap::builder::ValueParserFactory for CdTarget {
    type Parser = fn(&str) -> anyhow::Result<Self>;

    fn value_parser() -> Self::Parser {
        Self::parse
    }
}

#[derive(Debug, Args)]
pub struct HomeArgs {
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Open another window in Home even if the workspace has a shell there.
    #[arg(long, conflicts_with = "split")]
    pub window: bool,
    /// Open the shell beside this terminal's Rex block instead.
    #[arg(long)]
    pub split: bool,
}

#[derive(Debug, Args)]
pub struct EditArgs {
    /// Open this workspace's worktree, or a worktree, as w12, instead of the one containing the
    /// current directory.
    pub workspace: Option<WorktreeOrSpace>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Arguments forwarded to the editor.
    #[arg(last = true)]
    pub args: Vec<OsString>,
}

#[derive(Debug, Args)]
pub struct SetupArgs {
    /// Use this workspace's worktree, or a worktree, as w12, instead of the one containing the
    /// current directory.
    pub workspace: Option<WorktreeOrSpace>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Accept a failed setup as it is and mark the verified workspace ready.
    #[arg(long)]
    pub skip: bool,
    /// Set up the worktree, as w12, or its replica on this joined machine, by the number or name
    /// shoal network ls shows, or its ID; without a value, this machine. By default, on this
    /// machine if it has the worktree or a replica, else on the worktree's home machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
}

/// A worktree, as w12, or a space's worktree.
#[derive(Debug, Clone)]
pub enum WorktreeOrSpace {
    Worktree(shoal_protocol::model::WorktreeSelector),
    Space(SpaceArg),
}

impl WorktreeOrSpace {
    fn parse(text: &str) -> anyhow::Result<Self> {
        let number = shoal_protocol::model::WorktreeSelector::Number;
        match super::worktree_number(text) {
            Some(parsed) => parsed.map(|parsed| Self::Worktree(number(parsed))),
            None => SpaceArg::parse(text).map(Self::Space),
        }
    }
}

impl clap::builder::ValueParserFactory for WorktreeOrSpace {
    type Parser = fn(&str) -> anyhow::Result<Self>;

    fn value_parser() -> Self::Parser {
        Self::parse
    }
}

#[derive(Debug, Args)]
pub struct RefreshArgs {
    /// Use this workspace instead of the one containing the current directory.
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct CheckpointArgs {
    /// Use this workspace instead of the one containing the current directory.
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Describe the checkpoint in shoal restore's list, in at most 200 characters.
    #[arg(long)]
    pub name: Option<String>,
}

#[cfg(test)]
mod tests;
