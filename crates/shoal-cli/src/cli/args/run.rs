use std::ffi::OsString;

use crate::cli::args::space_arg::SpaceArg;
use clap::Args;

#[derive(Debug, Args)]
pub struct RunArgs {
    /// Configured command; omit it to execute the arguments after -- directly.
    pub name: Option<String>,
    /// Use this workspace instead of the one containing the current directory.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Run immediately without waiting for memory to become available.
    #[arg(long)]
    pub now: bool,
    /// Run the command in this process, ending with it, instead of in a
    /// runner that Shoal starts.
    #[arg(long)]
    pub attached: bool,
    #[arg(last = true)]
    pub args: Vec<OsString>,
}
