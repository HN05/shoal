//! Arguments of `shoal ci`.
use clap::{Args, Subcommand};

use crate::cli::args::space_arg::SpaceArg;
use crate::cli::args::{pull_input, run_input};

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum CiCommand {
    /// List the newest CI runs, on the workspace's branch or a chat's linked
    /// PR by default.
    Ls(ListArgs),
    /// Start a workflow run on a branch, also in another repository by the
    /// workflow's URL.
    ///
    /// It is a new run, not a rerun of a PR's checks; on Forgejo a failed
    /// check stays failed.
    Run(RunArgs),
    /// Rerun a run, or the failed checks on a PR's head; GitLab retries only
    /// a run's failed jobs.
    Rerun(CiRerunArgs),
    /// Cancel a running run, or the running checks on a PR's head.
    Cancel(CiCancelArgs),
    /// Approve a run that waits for approval, or every waiting run on a PR's
    /// head, with your own login; a workspace process approves as the agent
    /// account, as its `ci_approve` permission allows.
    ///
    /// Forges hold the runs of PRs from forks and first-time contributors
    /// until a maintainer approves them.
    Approve(CiApproveArgs),
}

#[derive(Debug, Args)]
pub struct CiRerunArgs {
    #[command(flatten)]
    pub target: Target,
    /// Rerun only the run's failed jobs.
    #[arg(long, requires = "run")]
    pub failed: bool,
}

#[derive(Debug, Args)]
pub struct CiCancelArgs {
    #[command(flatten)]
    pub target: Target,
}

#[derive(Debug, Args)]
pub struct CiApproveArgs {
    #[command(flatten)]
    pub subject: Subject,
}

#[derive(Debug, Args)]
pub struct Target {
    #[command(flatten)]
    pub subject: Subject,
    /// Act only on this check of the PR, as `shoal view` names it; repeat for
    /// more. Defaults to every failed or running check.
    #[arg(long = "check", value_name = "NAME", conflicts_with = "run")]
    pub checks: Vec<String>,
}

#[derive(Debug, Args)]
pub struct Subject {
    /// The run's web URL, as `shoal ci run` or a check links it, or the number
    /// in it; omit it to act on a PR's runs.
    #[arg(value_parser = run_input)]
    pub run: Option<crate::forge::items::reference::ItemInput>,
    /// Act on the runs on this PR's head, by number or URL; defaults to the
    /// linked PR.
    #[arg(long, value_name = "NUMBER_OR_URL", conflicts_with = "run", value_parser = pull_input)]
    pub pr: Option<crate::forge::items::reference::ItemInput>,
    /// Space, a workspace or chat, to use; defaults to the current workspace or
    /// chat, or a picker.
    #[arg(short = 's', long, conflicts_with = "repo")]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub repo: crate::cli::args::changes::TargetRepo,
}

#[derive(Debug, Args)]
pub struct ListArgs {
    /// Space, a workspace or chat, to use; defaults to the current workspace or
    /// chat, or a picker.
    #[arg(short = 's', long, conflicts_with = "repo")]
    pub space: Option<SpaceArg>,
    /// Branch whose runs to list; defaults to the workspace's branch, in a
    /// chat its linked PR's head, or else the repository's default branch.
    #[arg(long)]
    pub branch: Option<String>,
    /// List the runs on this PR's head commit, by number or URL.
    #[arg(long, value_name = "NUMBER_OR_URL", conflicts_with = "branch", value_parser = pull_input)]
    pub pr: Option<crate::forge::items::reference::ItemInput>,
    #[command(flatten)]
    pub repo: crate::cli::args::changes::TargetRepo,
    /// List only this workflow file's runs; GitLab has none.
    #[arg(long)]
    pub workflow: Option<String>,
    /// The most runs to list (1–100).
    #[arg(long, default_value_t = 10)]
    pub limit: usize,
}

#[derive(Debug, Args)]
#[command(group(clap::ArgGroup::new("space_or_repo").args(["space", "pr", "issue", "repo"])))]
pub struct RunArgs {
    /// Workflow file or ID, such as ci.yml, a Bitbucket custom pipeline, or
    /// the web URL of a workflow or its file, also of another repository,
    /// which workspace processes cannot start; GitLab runs the branch's
    /// pipeline and takes none.
    pub workflow: Option<String>,
    /// Space, a workspace or chat, to use; defaults to the current workspace or
    /// chat, or else the picker unless a URL names the workflow.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Branch to run on; defaults to the branch a workflow file's URL names,
    /// then the workspace's, the only one workspace processes may run on, or
    /// else, as in a chat, the repository's default branch; a chat's agent
    /// runs only on the branch of a workspace below it that --space names.
    #[arg(long)]
    pub branch: Option<String>,
    #[command(flatten)]
    pub repo: crate::cli::args::changes::TargetRepo,
    /// Pass a workflow input; repeat for more.
    #[arg(long = "input", value_name = "NAME=VALUE", value_parser = workflow_input)]
    pub inputs: Vec<(String, String)>,
}

fn workflow_input(input: &str) -> Result<(String, String), String> {
    match input.split_once('=') {
        Some((name, value)) if !name.trim().is_empty() => Ok((name.into(), value.into())),
        _ => Err("expected NAME=VALUE".into()),
    }
}
