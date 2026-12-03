//! Arguments of `shoal run`.
use std::ffi::OsString;

use crate::cli::args::space_arg::SpaceArg;
use clap::Args;

#[derive(Debug, Args)]
pub struct RunArgs {
    /// Configured command; omit it to execute the arguments after -- directly.
    pub name: Option<String>,
    /// Workspace to use; defaults to the current workspace or picker.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Run it now, without waiting for the memory its earlier runs used.
    #[arg(long)]
    pub now: bool,
    #[arg(last = true)]
    pub args: Vec<OsString>,
}
