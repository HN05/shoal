use clap::{Args, Subcommand};

use crate::cli::args::space_arg::SpaceArg;
use crate::{
    cli::args::{ConfirmationArgs, SpaceTargetArgs, transfer::MoveArgs},
    forge::items::action::MergeMethod,
};

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum LifecycleCommand {
    /// Stop agents and processes without removing their spaces.
    ///
    /// Use `shoal resume` to restore agents. Shoal asks each restored agent to
    /// rerun any stopped commands it still needs. If no agent resumes, Shoal
    /// prints the commands for you to run.
    ///
    /// Stopping a space cancels queued agent launches for that space. You can
    /// also select a queued agent directly.
    ///
    /// Use --processes to stop only untracked processes in the selected spaces.
    /// Use --leftovers to stop only processes left behind after their parent
    /// exited. Both options default to the current space.
    Stop(StopArgs),
    /// Cancel current turns and leave the agents running.
    ///
    /// Shoal checks every selected space before interrupting any turn.
    /// It leaves idle agents alone. Send a new message to start another turn
    /// or use `shoal resume` to continue an interrupted turn.
    Interrupt(InterruptArgs),
    /// Remove spaces and release their resources.
    ///
    /// Removing a space first removes the spaces below it and stops its agent. A branch goes
    /// too when a remote or the default branch has all its commits; otherwise it stays.
    /// Deleting uncommitted changes or commits on a detached HEAD needs confirmation, asked
    /// once for every space.
    ///
    /// A space's removal goes on in the background once Shoal has reserved it and checked that
    /// it can go; a failure after that keeps the space and arrives as a notification.
    Rm(RmArgs),
    /// Take over a descendant's work and remove the original space.
    ///
    /// Its branch merges into the branch of the workspace that takes it, by `-X` or [merge]
    /// method, and its uncommitted files carry over there as uncommitted changes. Its links,
    /// attached files and open threads go with the work, and the spaces below it move up one
    /// level. A space whose work is not done at its HEAD, or that a chat in its worktree has not
    /// finished, needs `--force`, which stops their agents first. Its removal keeps a
    /// checkpoint, from which `shoal restore` reopens its files.
    Absorb(AbsorbArgs),
    /// Clean up eligible spaces, retained branches, build outputs and caches.
    ///
    /// Without a kind, lists them; on a terminal, a picker offers them, where Tab selects several
    /// and nothing starts selected.
    Cleanup {
        #[command(subcommand)]
        kind: Option<CleanupKind>,
        #[command(flatten)]
        args: CleanupArgs,
    },
    /// Move workspaces and chats to another machine, over SSH or through a file.
    ///
    /// Shoal transfers the space and its agent sessions under the same space ID.
    /// Use --keep to copy the space and leave the original running. On a terminal,
    /// Shoal asks for a destination if you omit one.
    ///
    /// Use --machine to move between online machines on your Shoal network.
    /// Child spaces stay on the source machine unless you specify --recursive.
    /// SSH and file transfers include child spaces by default.
    ///
    /// Use --ssh to transfer directly to another host. Shoal clones the repository
    /// from its origin if needed. Shoal removes the original only after the import
    /// succeeds. If the connection drops, check the destination before resuming
    /// agents on the source machine.
    ///
    /// Use -o to export an archive for `shoal restore --from`. By default, Shoal
    /// removes the original after export. The archive includes the workspace
    /// checkpoint, branch history beyond the default branch, links and saved agent
    /// sessions. You can also export a removed space and the spaces removed with it.
    Move(MoveArgs),
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum CleanupKind {
    /// Remove the spaces, workspaces and chats, idle or merged cleanup would remove, without
    /// waiting for their idle periods.
    ///
    /// Applies where those rules are disabled; held, busy, unpushed or unmerged dirty workspaces and
    /// running chats are kept, and the unsaved files of merged ones go into their checkpoints.
    /// Spaces, by number, ID or issue or PR URL, limit it to those.
    Spaces(CleanupSpacesArgs),
    /// Delete branches Shoal kept when it removed their workspaces, with the commits only they have.
    ///
    /// Removal keeps a branch only while some of its commits are on no remote and not on the
    /// default branch, and deletes it once they are. Without names or --all, choose them in a
    /// picker, where Tab selects several.
    Branches(CleanupBranchesArgs),
    /// Empty the shared caches of repositories without running executions.
    Caches(CleanupCachesArgs),
    /// Reset build outputs to the seed, largest first. Skip worktrees running `shoal run`.
    /// Name spaces to include gains below 1 GiB.
    Outputs(CleanupOutputsArgs),
}

#[derive(Debug, Args)]
pub struct CleanupOutputsArgs {
    /// Preview or apply cleanup on a joined machine by number, name or ID. Omit the value for this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
    pub spaces: Vec<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct CleanupSpacesArgs {
    pub spaces: Vec<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct CleanupBranchesArgs {
    pub names: Vec<String>,
    /// Delete every kept branch.
    #[arg(short = 'A', long, conflicts_with = "names")]
    pub all: bool,
}

#[derive(Debug, Args)]
pub struct CleanupCachesArgs {
    /// Preview or apply cleanup on a joined machine by number, name or ID. Omit the value for this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
}

#[derive(Debug, Args)]
pub struct CleanupArgs {
    /// Preview cleanup without changing anything.
    #[arg(long, global = true)]
    pub dry_run: bool,
    /// Limit cleanup to a repository by number, name or ID.
    #[arg(short = 'r', long, global = true)]
    pub repo: Option<String>,
    /// Confirm branch deletion, actions on sets and cleanup on the selected machine.
    #[arg(short = 'y', long, global = true)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct InterruptArgs {
    #[arg(value_name = "SPACE")]
    pub space: Vec<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct StopArgs {
    #[command(flatten)]
    pub targets: SpaceTargetArgs,
    /// Treat executions Shoal cannot prove ended as stopped without asking.
    #[arg(short = 'y', long)]
    pub yes: bool,
    /// Keep running the spaces below the selected ones.
    #[arg(long, conflicts_with_all = ["all", "machines"])]
    pub skip_children: bool,
    /// Stop only the processes Shoal does not track, leftovers included.
    #[arg(
        long,
        conflicts_with_all = ["all", "machines", "yes", "skip_children", "leftovers"]
    )]
    pub processes: bool,
    /// Stop only leftovers.
    #[arg(long, conflicts_with_all = ["all", "machines", "yes", "skip_children"])]
    pub leftovers: bool,
}

#[derive(Debug, Args)]
pub struct AbsorbArgs {
    /// The space to absorb, by number, ID or issue or PR URL.
    #[arg(value_name = "SPACE", required_unless_present_any = ["pr", "issue"])]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// The space that takes its work, by number, ID or issue or PR URL; defaults to your own space, or from your
    /// terminal to the absorbed space's parent.
    #[arg(long, value_name = "SPACE")]
    pub into: Option<SpaceArg>,
    /// How its branch merges, by [merge] method when left out, and else by a fast-forward or
    /// merge commit.
    #[arg(short = 'X', long, value_enum)]
    pub method: Option<MergeMethod>,
    /// The commit message of a squash.
    #[arg(long)]
    pub message: Option<String>,
    /// Leave its uncommitted files behind instead of carrying them over; its checkpoint keeps
    /// them.
    #[arg(long)]
    pub discard_uncommitted: bool,
    /// Absorb work that is not done, stopping its agents first, or leave behind code that the
    /// space taking it has no branch for.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct RmArgs {
    #[arg(value_name = "SPACE")]
    pub space: Vec<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    #[command(flatten)]
    pub confirmation: ConfirmationArgs,
    /// Wait until each space is removed, reporting the branches kept.
    #[arg(long)]
    pub wait: bool,
}
