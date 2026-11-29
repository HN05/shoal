//! Arguments of `shoal run`.
use std::ffi::OsString;

use clap::Args;
use shoal_protocol::space_names::SpaceSelector;

#[derive(Debug, Args)]
pub struct RunArgs {
    /// Configured command; omit it to execute the arguments after -- directly.
    pub name: Option<String>,
    /// Workspace to use; defaults to the current workspace or picker.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceSelector>,
    /// Run it now, without waiting for the memory its earlier runs used.
    #[arg(long)]
    pub now: bool,
    #[arg(last = true)]
    pub args: Vec<OsString>,
}
