use std::path::PathBuf;

use clap::Args;

use crate::cli::args::ConfirmationArgs;
use crate::cli::args::space_arg::SpaceArg;
use shoal_ids::checkpoint_numbers::CheckpointNumber;

#[derive(Debug, Args)]
pub struct MoveArgs {
    #[arg(conflicts_with = "all", value_name = "SPACE")]
    pub space: Vec<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Move all spaces in the repository selected by --repo.
    #[arg(
        short = 'A',
        long,
        requires = "repository",
        conflicts_with = "ItemSpace"
    )]
    pub all: bool,
    /// Choose the repository for --all.
    #[arg(short = 'r', long = "repo", requires = "all")]
    pub repository: Option<String>,
    /// Connect over SSH using a host, user@host or SSH alias.
    #[arg(long, value_name = "HOST", conflicts_with_all = ["output", "machine"])]
    pub ssh: Option<String>,
    /// Choose an online machine by number, name or ID from shoal network ls.
    /// Use --machine without a value to move spaces to this machine.
    #[arg(
        long,
        value_name = "MACHINE",
        num_args = 0..=1,
        default_missing_value = "",
        conflicts_with = "output"
    )]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
    /// Write an archive to a file or use - for standard output. For several spaces
    /// or --all, specify a directory so Shoal can write separate archives.
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<PathBuf>,
    /// Copy spaces and leave the originals running. The copy of a space with a
    /// worktree gets its own branch. Any other copy starts with a fork of the
    /// original session.
    #[arg(long)]
    pub keep: bool,
    /// Copy an earlier checkpoint. Run shoal restore --checkpoint to list checkpoint numbers.
    #[arg(long, requires = "keep", conflicts_with = "all", value_name = "N")]
    pub checkpoint: Option<CheckpointNumber>,
    /// Include child spaces. This is the default for SSH and file transfers.
    #[arg(long, overrides_with = "no_recursive")]
    pub recursive: bool,
    /// Leave unselected children on the source machine. With --machine, children keep
    /// their parent. Otherwise, they move up one level.
    #[arg(long, overrides_with = "recursive")]
    pub no_recursive: bool,
    /// Keep agents stopped at the destination until you run shoal resume.
    #[arg(long, conflicts_with = "output")]
    pub no_resume: bool,
    /// Specify the remote shoal executable if SSH cannot find it on PATH.
    #[arg(long, value_name = "PATH", conflicts_with_all = ["output", "machine"])]
    pub shoal: Option<String>,
    #[command(flatten)]
    pub confirmation: ConfirmationArgs,
}

impl MoveArgs {
    /// Whether the spaces below each space go with it: as `--recursive` or
    /// `--no-recursive` says, else as the destination does by `default`.
    pub fn recursive(&self, default: bool) -> bool {
        match (self.recursive, self.no_recursive) {
            (true, _) => true,
            (_, true) => false,
            _ => default,
        }
    }
}
