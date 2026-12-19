use std::path::PathBuf;

use clap::{ArgGroup, Args, Subcommand};

use crate::{
    cli::args::{ConfirmationArgs, changes::TargetRepo},
    forge::conventions::labels::change::LabelColor,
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
    /// List, create, edit and delete the labels a repository's issues and PRs
    /// can take.
    Label {
        #[command(subcommand)]
        command: LabelCommand,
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

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum LabelCommand {
    /// List the labels the repository's issues and PRs can take, with their
    /// colors and descriptions: the repository's own, then those it inherits
    /// from its organization or group.
    Ls(LabelLsArgs),
    /// Create a label in the repository.
    ///
    /// Workspace processes create it as the agent account where their
    /// space's `labels` permission is `direct`, and propose it for approval
    /// where it is `propose`.
    Create(LabelCreateArgs),
    /// Rename or edit one of the repository's own labels, keeping what no
    /// option changes.
    ///
    /// Config and filters that name the label keep its old name. Workspace
    /// processes edit it as their space's `labels` permission allows.
    Edit(LabelEditArgs),
    /// Delete one of the repository's own labels, which every issue and PR
    /// loses.
    ///
    /// Shows the open issues and PRs that carry the label and asks before
    /// deleting; `--yes` answers without a terminal. Workspace processes
    /// delete it as their space's `labels` permission allows: `propose`
    /// shows the same counts to the approver instead.
    Delete(LabelDeleteArgs),
}

#[derive(Debug, Args)]
pub struct LabelLsArgs {
    #[command(flatten)]
    pub repository: RepositoryArgs,
}

#[derive(Debug, Args)]
pub struct LabelCreateArgs {
    /// Name of the new label.
    pub name: String,
    /// Color as six hexadecimal digits, with or without a leading `#`.
    #[arg(long, default_value = "ededed", value_parser = label_color)]
    pub color: LabelColor,
    #[arg(long, default_value = "")]
    pub description: String,
    #[command(flatten)]
    pub exclusivity: ExclusivityArgs,
    #[command(flatten)]
    pub repo: TargetRepo,
}

#[derive(Debug, Args)]
#[command(group(
    ArgGroup::new("change")
        .required(true)
        .multiple(true)
        .args(["name", "color", "description", "exclusive", "no_exclusive"])
))]
pub struct LabelEditArgs {
    /// Current name of the label.
    pub label: String,
    /// Rename the label.
    #[arg(long)]
    pub name: Option<String>,
    /// New color as six hexadecimal digits, with or without a leading `#`.
    #[arg(long, value_parser = label_color)]
    pub color: Option<LabelColor>,
    /// New description; an empty one clears it.
    #[arg(long)]
    pub description: Option<String>,
    #[command(flatten)]
    pub exclusivity: ExclusivityArgs,
    #[command(flatten)]
    pub repo: TargetRepo,
}

#[derive(Debug, Args)]
pub struct LabelDeleteArgs {
    /// Name of the label.
    pub name: String,
    #[command(flatten)]
    pub repo: TargetRepo,
    #[command(flatten)]
    pub confirmation: ConfirmationArgs,
}

#[derive(Debug, Args)]
pub struct ExclusivityArgs {
    /// Make the label exclusive, so an item takes one label of its scope,
    /// on forges that store the setting.
    #[arg(long, conflicts_with = "no_exclusive")]
    pub exclusive: bool,
    /// Make the label non-exclusive.
    #[arg(long)]
    pub no_exclusive: bool,
}

impl ExclusivityArgs {
    /// The exclusivity asked for, if either flag asks.
    pub fn requested(&self) -> Option<bool> {
        (self.exclusive || self.no_exclusive).then_some(self.exclusive)
    }
}

pub(in crate::cli) fn label_color(text: &str) -> Result<LabelColor, String> {
    LabelColor::parse(text).map_err(|error| error.to_string())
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
