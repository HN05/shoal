//! Arguments of `shoal repo` and `shoal forge`.
use std::{ffi::OsString, path::PathBuf};

use clap::{Args, Subcommand};

use crate::{
    agent::Agent,
    cli::args::{AgentParser, ConfirmationArgs, ModelArgs},
};

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum RepositoryCommand {
    /// Register and manage repositories; omit the subcommand for a menu.
    Repo {
        #[command(flatten)]
        menu: RepoMenuArgs,
        #[command(subcommand)]
        command: Option<RepoCommand>,
    },
    /// Inspect and access the current repository's forge.
    Forge {
        #[command(subcommand)]
        command: ForgeCommand,
    },
}

#[derive(Debug, Args)]
pub struct RepositoryArgs {
    /// Read another repository: a registered repository's number or name, OWNER/NAME
    /// on the current repository's forge, or a repository URL on any forge;
    /// defaults to the current workspace's or checkout's repository.
    #[arg(short = 'r', long, value_name = "REPOSITORY")]
    pub repo: Option<String>,
}

#[derive(Debug, Args)]
pub struct CapabilitiesArgs {
    #[command(flatten)]
    pub repository: RepositoryArgs,
}

#[derive(Debug, Args)]
pub struct ReactionsArgs {
    #[command(flatten)]
    pub repository: RepositoryArgs,
}

#[derive(Debug, Args)]
pub struct LabelsArgs {
    #[command(flatten)]
    pub repository: RepositoryArgs,
}

// `shoal repo` without a subcommand, which opens the repository menu. A doc
// comment here would replace the command's description.
#[derive(Debug, Args)]
pub struct RepoMenuArgs {}

#[derive(Debug, Args)]
pub struct ApiArgs {
    /// Path under the forge's API root, where `{owner}` and `{repo}` name the
    /// repository, such as `repos/{owner}/{repo}/branches`.
    pub path: String,
    /// HTTP method; defaults to POST with --input and GET otherwise.
    #[arg(short = 'X', long, value_enum, ignore_case = true)]
    pub method: Option<crate::forge::raw::HttpMethod>,
    /// JSON request body from a file, or `-` for standard input.
    #[arg(long, value_name = "FILE")]
    pub input: Option<PathBuf>,
    /// Send it for another repository, which `{owner}` and `{repo}` then
    /// name: a registered repository's number or name, OWNER/NAME on the current
    /// repository's forge, or a repository URL on any forge; defaults to the
    /// current workspace's or checkout's repository.
    #[arg(short = 'r', long, value_name = "REPOSITORY")]
    pub repo: Option<String>,
}

#[derive(Debug, Args)]
pub struct DownloadArgs {
    /// URL of an image or attached file on the repository's forge, such as
    /// one in a PR's description.
    pub url: String,
    /// File to write, or `-` for standard output.
    #[arg(short, long, value_name = "FILE")]
    pub output: PathBuf,
    /// Download from another repository's forge: a registered repository's number or
    /// name, OWNER/NAME on the current repository's forge, or a repository
    /// URL on any forge; defaults to the current workspace's or checkout's
    /// repository.
    #[arg(short = 'r', long, value_name = "REPOSITORY")]
    pub repo: Option<String>,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ForgeCommand {
    /// List what the repository's forge supports.
    Capabilities(CapabilitiesArgs),
    /// List the reactions the repository's forge allows.
    Reactions(ReactionsArgs),
    /// Send a request to the repository's forge API and print its JSON response.
    ///
    /// Workspace processes send it as the agent account, and only GET unless
    /// their space's `api_writes` permission lets them send others to its
    /// repository; anyone else sends any request with your own logins.
    Api(ApiArgs),
    /// Download an image or attached file from the repository's forge.
    ///
    /// Uses the login Shoal uses there, so files of a private repository
    /// load; URLs on other hosts are refused.
    Download(DownloadArgs),
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum RepoCommand {
    /// List the repository's labels with their descriptions.
    Labels(LabelsArgs),
    /// Fetch a repository's remote and fast-forward its default branch.
    ///
    /// Never pushes or changes workspace branches; rebase or merge onto the
    /// updated branch with Git.
    Sync(RepoSyncArgs),
    /// Show the path and contents of the repository's local config.
    Config(RepoConfigArgs),
    /// Register a local checkout (no remote required), or clone a repository URL.
    Add(RepoAddArgs),
    Rename(RepoRenameArgs),
    /// Share a repository with the network's other machines, which register and clone it.
    Share(RepoShareArgs),
    /// Stop sharing a repository; the other machines keep their registrations.
    Unshare(RepoUnshareArgs),
    /// Have an agent write the repository's Shoal config in a workspace on
    /// shoal-setup, then commit it or save it locally, as you choose.
    Setup(RepoSetupArgs),
    /// Delete a repository checkout and all its Shoal workspaces and resources, on this or other
    /// joined machines.
    ///
    /// Uncommitted and unpushed work is permanently lost.
    Rm(RepoRmArgs),
    /// Move every repository directory, with its workspaces and clone, and the files of the chats
    /// without a repository into root_dir.
    Move(RepoMoveArgs),
    Ls(RepoLsArgs),
}

#[derive(Debug, Args)]
pub struct RepoSyncArgs {
    /// Registered repository; defaults to the current checkout or workspace.
    pub repository: Option<String>,
}

#[derive(Debug, Args)]
pub struct RepoConfigArgs {
    /// Registered repository; defaults to the current checkout or workspace, else a picker.
    pub repository: Option<String>,
}

#[derive(Debug, Args)]
pub struct RepoAddArgs {
    #[arg(value_hint = clap::ValueHint::DirPath)]
    pub source: String,
    #[arg(long)]
    pub name: Option<String>,
    /// Clone this URL into this exact directory instead of root_dir/<name>/.checkout.
    #[arg(long)]
    pub path: Option<PathBuf>,
    /// Share it with the network's other machines, which register and clone it.
    #[arg(long)]
    pub shared: bool,
}

#[derive(Debug, Args)]
pub struct RepoRenameArgs {
    /// Registered repository; defaults to the current checkout or workspace, else a picker.
    pub repository: Option<String>,
    /// New name; omit to enter one.
    pub name: Option<String>,
}

#[derive(Debug, Args)]
pub struct RepoShareArgs {
    /// Registered repository; defaults to the current checkout or workspace, else a picker.
    pub repository: Option<String>,
}

#[derive(Debug, Args)]
pub struct RepoUnshareArgs {
    /// Registered repository; defaults to the current checkout or workspace, else a picker.
    pub repository: Option<String>,
}

#[derive(Debug, Args)]
pub struct RepoSetupArgs {
    /// Registered repository; defaults to the current checkout or workspace, else a picker.
    pub repository: Option<String>,
    /// Run in this terminal instead of a new tab or detached session.
    #[arg(short = 'H', long)]
    pub here: bool,
    /// Agent to start; defaults to agent.default, otherwise a picker.
    #[arg(short = 'a', long, value_parser = AgentParser)]
    pub agent: Option<Agent>,
    #[command(flatten)]
    pub model: ModelArgs,
    /// Arguments forwarded to the agent.
    #[arg(last = true)]
    pub args: Vec<OsString>,
}

#[derive(Debug, Args)]
pub struct RepoRmArgs {
    /// Registered repository, here or on another joined machine; defaults to the current
    /// checkout or workspace, else a picker.
    pub repository: Option<String>,
    /// Remove it on the joined machine MACHINE names, by the number, name or ID shoal
    /// network ls shows; without a value, this machine. Repeatable.
    #[arg(
        long,
        value_name = "MACHINE",
        num_args = 0..=1,
        default_missing_value = "",
        conflicts_with = "all"
    )]
    pub machine: Vec<shoal_protocol::hub::MachineSelector>,
    /// Remove it on every joined machine that registers it.
    #[arg(short = 'A', long)]
    pub all: bool,
    /// Delete the checkout's linked worktrees outside Shoal with it, whatever they hold.
    #[arg(long)]
    pub force: bool,
    #[command(flatten)]
    pub confirmation: ConfirmationArgs,
}

#[derive(Debug, Args)]
pub struct RepoLsArgs {}

#[derive(Debug, Args)]
pub struct RepoMoveArgs {
    /// New root directory, saved as root_dir first; omit to use the configured one.
    #[arg(value_hint = clap::ValueHint::DirPath)]
    pub root: Option<PathBuf>,
    /// Keep root_dir a regular directory instead of a link to one Spotlight skips (macOS).
    #[arg(long)]
    pub regular_dir: bool,
    #[command(flatten)]
    pub confirmation: ConfirmationArgs,
}
