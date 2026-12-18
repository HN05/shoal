//! Shoal's production Git access: the Git commands it runs and the reads it
//! makes in process with `gix`. See `docs/design/git.md`.
pub mod branch;
pub mod branch_name;
pub mod bundle;
pub mod changes;
pub mod clone_base;
pub mod code_versions;
pub(crate) mod config;
pub mod config_env;
pub mod conflicts;
pub mod copy;
pub mod default_branch;
pub mod destinations;
pub mod detached;
pub mod diff;
pub mod display;
pub mod existing_branch;
pub mod fetch;
pub mod files;
pub mod fold;
pub mod fork_head;
pub mod ignored;
pub mod left_out;
pub mod merge;
pub mod merge_into;
mod origins;
pub use origins::{origin_url, origins};
mod merge_methods;
mod merge_tree;
pub(crate) mod predicates;
pub use predicates::{contains, has_commit, is_ancestor, ref_exists};
pub mod push_gate;
pub mod push_gates;
mod push_target;
pub(crate) use push_target::add_push_refspecs;
pub use push_target::{
    PushTarget, push_remote, push_target, settle_push_refspecs, workspace_push_branches,
    workspace_push_remotes,
};
pub(crate) mod queries;
pub use queries::{HeadState, head_state};
pub use queries::{
    bare_flag_problem, checked_out_branch, checkout_dirs, common_dir, containing_worktree, git_dir,
    head_and_branch, latest_subject, log_stat, revision, symbolic_revision, verify_revision,
    worktree_root,
};
pub(crate) use queries::{config_value, git_path};
pub mod checkpoint;
pub mod profile;
mod reader;
pub(crate) mod refs;
mod remotes;
pub(crate) use remotes::{RemoteUrls, config_values, fetched_into, remote_urls};
pub use remotes::{configured_remote_url, remote_names, remote_push_urls, remote_url};
pub mod remote_deletion;
pub mod revert;
pub(crate) mod scratch;
pub mod seed;
pub mod series;
pub mod source_clone;
pub mod status;
mod temporary_index;
pub mod unmerge;
pub mod upstream;
mod version;
pub mod worktree;
mod worktree_add;
mod worktree_list;
pub use worktree_list::{Worktree, checkout_of, listed_checkout_of, listed_worktrees, worktrees};

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use shoal_refs::{BranchName, CommitId};
use tokio::process::Command;

use shoal_core::{env, fsutil, paths, repository, shell, workers};
use shoal_forge_types as forge;
use shoal_protocol::{model, time};
use shoal_subprocess as subprocess;

const PROGRAM: &str = "git";

/// A Git command still running after this long is presumed hung, as on a
/// volume that stopped answering, and is stopped. Clones, whose time grows
/// with the repository, have no limit.
const TIMEOUT: Duration = Duration::from_secs(600);

pub(crate) fn bounded(command: Command) -> subprocess::Run {
    unbounded(command).timeout(TIMEOUT)
}

fn unbounded(command: Command) -> subprocess::Run {
    subprocess::Run::new(command).after_spawn(move_to_last_score)
}

/// Called once Git starts, rather than leave it at the daemon's floor, so a
/// Git process holding gigabytes ranks beside the work it serves. A
/// `pre_exec` hook would make every spawn fork the daemon instead of using
/// `posix_spawn`.
pub(crate) fn move_to_last_score(pid: u32) {
    let _ = shoal_core::process::oom::move_to_last(pid);
}

async fn output(command: Command) -> Result<String> {
    bounded(command).output().await
}

async fn output_unless(command: Command, absent: i32) -> Result<Option<String>> {
    let description = format!("{:?}", command.as_std().get_args().collect::<Vec<_>>());
    let output = bounded(command).capture().await;
    if let Ok(output) = &output
        && output.status.code() == Some(absent)
    {
        return Ok(None);
    }
    subprocess::checked_output(&format!("git {description}"), output).map(Some)
}

pub const LOCAL_REFS: &str = "refs/heads/";
pub(crate) const REMOTE_REFS: &str = "refs/remotes/";

pub(crate) const FETCH_SAFE_ARGS: &[&str] = &[
    "fetch",
    "--no-tags",
    "--no-recurse-submodules",
    "--no-write-fetch-head",
];

pub fn local_ref(name: &BranchName) -> String {
    format!("{LOCAL_REFS}{name}")
}

pub fn strip_local(reference: &str) -> Option<&str> {
    reference.strip_prefix(LOCAL_REFS)
}

pub fn remote_ref(remote: &str, name: &str) -> String {
    format!("{REMOTE_REFS}{remote}/{name}")
}

/// Keep the remote qualification intact: remote names may contain slashes.
pub fn strip_remote(reference: &str) -> Option<&str> {
    reference.strip_prefix(REMOTE_REFS)
}

/// Revision expressions, `HEAD`, and local
/// branches or tags that Git would resolve first are not remote branches.
/// The longest remote wins, since remote names may contain slashes.
pub async fn remote_branch(repo: &Path, base: &str) -> Result<Option<(String, BranchName)>> {
    let Some(qualified) = remote_branch_name(repo, base).await? else {
        return Ok(None);
    };
    let remotes = remote_names(repo).await?;
    Ok(split_remote_branch(qualified, &remotes))
}

pub async fn remote_branch_among(
    repo: &Path,
    base: &str,
    remotes: &[String],
) -> Result<Option<(String, BranchName)>> {
    let name = remote_branch_name(repo, base).await?;
    Ok(name.and_then(|qualified| split_remote_branch(qualified, remotes)))
}

async fn remote_branch_name<'a>(repo: &Path, base: &'a str) -> Result<Option<&'a str>> {
    let short = base.strip_prefix("remotes/");
    let qualified = strip_remote(base).or(short);
    if qualified.is_none() {
        for prefix in [LOCAL_REFS, "refs/tags/"] {
            let shadow = format!("{prefix}{base}");
            if ref_exists(repo, &shadow).await? {
                return Ok(None);
            }
        }
    }
    let qualified = qualified.unwrap_or(base);
    if qualified.contains(['~', '^', ':', '?', '*', '[', '\\', ' ']) || qualified.contains("@{") {
        return Ok(None);
    }
    Ok(Some(qualified))
}

fn split_remote_branch(qualified: &str, remotes: &[String]) -> Option<(String, BranchName)> {
    let mut remotes: Vec<&str> = remotes.iter().map(String::as_str).collect();
    remotes.sort_by_key(|remote| std::cmp::Reverse(remote.len()));
    remotes.into_iter().find_map(|remote| {
        let branch = qualified.strip_prefix(&format!("{remote}/"))?;
        (!branch.is_empty() && branch != "HEAD").then(|| (remote.to_owned(), branch.into()))
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteHead {
    pub(crate) name: String,
    pub(crate) commit: CommitId,
}

pub async fn remote_heads(repo: &Path, remote: &str) -> Result<Vec<RemoteHead>> {
    let listing = run_isolated(repo, &["ls-remote", "--heads", "--", remote]).await?;
    Ok(listing
        .lines()
        .filter_map(|line| {
            let (commit, name) = line.split_once('\t')?;
            Some(RemoteHead {
                name: name.to_owned(),
                commit: commit.into(),
            })
        })
        .collect())
}

pub async fn remote_tags(repo: &Path, remote: &str) -> Result<Vec<RemoteHead>> {
    let listing = run_isolated(repo, &["ls-remote", "--tags", "--", remote]).await?;
    let mut tags: Vec<RemoteHead> = Vec::new();
    for line in listing.lines() {
        let Some((commit, name)) = line.split_once('\t') else {
            continue;
        };
        // Git lists an annotated tag's commit right after it, as `<tag>^{}`.
        match name.strip_suffix("^{}") {
            Some(tag) => {
                if let Some(listed) = tags.iter_mut().find(|listed| listed.name == tag) {
                    listed.commit = commit.into();
                }
            }
            None => tags.push(RemoteHead {
                name: name.to_owned(),
                commit: commit.into(),
            }),
        }
    }
    Ok(tags)
}

pub async fn present_heads(repo: &Path, heads: &[RemoteHead]) -> Result<Vec<RemoteHead>> {
    if heads.is_empty() {
        return Ok(Vec::new());
    }
    let mut args = vec!["rev-list", "--no-walk", "--ignore-missing"];
    args.extend(heads.iter().map(|head| head.commit.as_str()));
    let present = run_isolated(repo, &args).await?;
    let present: Vec<&str> = present.lines().collect();
    Ok(heads
        .iter()
        .filter(|head| present.contains(&head.commit.as_str()))
        .cloned()
        .collect())
}

pub async fn remote_has_branch(repo: &Path, remote: &str, branch: &BranchName) -> Result<bool> {
    let heads = run_isolated(
        repo,
        &["ls-remote", "--heads", "--", remote, &local_ref(branch)],
    )
    .await?;
    Ok(!heads.trim().is_empty())
}

pub async fn pushed_commit(
    repo: &Path,
    remote: &str,
    branch: &BranchName,
) -> Result<Option<CommitId>> {
    let url = run_isolated(repo, &["remote", "get-url", "--push", remote]).await?;
    let heads = run_isolated(
        repo,
        &["ls-remote", "--heads", "--", url.trim(), &local_ref(branch)],
    )
    .await?;
    Ok(heads
        .split_once('\t')
        .map(|(commit, _)| commit.trim().into()))
}

/// Queries skip optional locks, so a status that refreshes the index never holds the
/// lock a concurrent Git command in the same worktree needs. Every Git
/// process Shoal starts for itself carries the option, which tells its
/// processes from a test fixture's in `scripts/profile_tests.py --git`.
pub(crate) fn command(repo: &Path) -> Command {
    let mut command = Command::new(PROGRAM);
    command.arg("--no-optional-locks").arg("-C").arg(repo);
    crate::env::hand_down(command.as_std_mut());
    command
}

pub fn isolated_command(repo: &Path) -> Command {
    let mut command = command(repo);
    command
        .args(["-c", "core.hooksPath=/dev/null"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("SSH_ASKPASS_REQUIRE", "never");
    command
}

pub(crate) fn isolated_command_without_submodules(repo: &Path) -> Command {
    let mut command = isolated_command(repo);
    command.args(["-c", "submodule.recurse=false"]);
    command
}

pub(crate) async fn run_without_submodules(repo: &Path, args: &[&str]) -> Result<String> {
    let mut command = isolated_command_without_submodules(repo);
    command.args(args);
    output(command).await
}

/// Native fetch refuses a checked-out destination and a non-fast-forward,
/// including a branch that became checked out since discovery.
pub async fn fast_forward_local(repo: &Path, rev: &str, reference: &str) -> Result<String> {
    run_isolated(
        repo,
        &[FETCH_SAFE_ARGS, &[".", &format!("{rev}:{reference}")]].concat(),
    )
    .await
}

pub async fn run(repo: &Path, args: &[&str]) -> Result<String> {
    let mut command = command(repo);
    command.args(args);
    output(command).await
}

pub async fn run_isolated(repo: &Path, args: &[&str]) -> Result<String> {
    let mut command = isolated_command(repo);
    command.args(args);
    output(command).await
}

pub fn diff_command(rev: &str) -> Vec<OsString> {
    [PROGRAM, "diff", rev, "--"]
        .into_iter()
        .map(OsString::from)
        .collect()
}

pub fn push_command(target: &PushTarget, branch: &BranchName) -> Vec<OsString> {
    let (source, destination) = (local_ref(branch), local_ref(&target.branch));
    [
        PROGRAM,
        "push",
        "--set-upstream",
        "--",
        &target.remote,
        &format!("{source}:{destination}"),
    ]
    .into_iter()
    .map(OsString::from)
    .collect()
}

pub(crate) fn clear_bare_flag_command(path: &Path) -> String {
    crate::shell::quote(&[
        PROGRAM,
        "-C",
        &path.to_string_lossy(),
        "config",
        "core.bare",
        "false",
    ])
}

pub fn approved_push_command(push: &shoal_protocol::approvals::PushSpecification) -> Vec<OsString> {
    let mut command = vec![OsString::from(PROGRAM), "push".into()];
    if let Some(replaces) = &push.replaces {
        command.push(format!("--force-with-lease={}:{replaces}", push.destination).into());
    }
    let source = push
        .commit
        .as_ref()
        .map(CommitId::as_str)
        .unwrap_or_default();
    command.extend([
        "--".into(),
        OsString::from(push.target()),
        format!("{source}:{}", push.destination).into(),
    ]);
    command
}

pub(crate) fn porcelain_push_args(
    url: &str,
    refspecs: &[String],
    leases: &[(&str, &str)],
) -> Vec<String> {
    let mut args = vec![
        "push".to_owned(),
        "--porcelain".into(),
        "--no-verify".into(),
    ];
    for (destination, expected) in leases {
        args.push(format!("--force-with-lease={destination}:{expected}"));
    }
    args.extend(["--".to_owned(), url.to_owned()]);
    args.extend(refspecs.iter().cloned());
    args
}

pub async fn track_pushed_branch(
    repo: &Path,
    branch: &BranchName,
    remote: &str,
    destination: &str,
) -> Result<()> {
    if !remote_names(repo).await?.iter().any(|name| name == remote) {
        return Ok(());
    }
    let key = format!("branch.{branch}.remote");
    if config_value(repo, &key).await?.is_some() {
        return Ok(());
    }
    run_isolated(repo, &["config", &key, remote]).await?;
    let merge = format!("branch.{branch}.merge");
    run_isolated(repo, &["config", &merge, destination]).await?;
    Ok(())
}

pub const FORK_REMOTE: &str = "fork";

pub async fn clone(source: &str, destination: &Path, fork: Option<&str>) -> Result<()> {
    unbounded(clone_command(source, destination, fork))
        .output()
        .await?;
    Ok(())
}

fn clone_command(source: &str, destination: &Path, fork: Option<&str>) -> Command {
    let mut command = Command::new(PROGRAM);
    crate::env::hand_down(command.as_std_mut());
    command.args(["--no-optional-locks", "clone"]);
    if let Some(url) = fork {
        for setting in [
            format!("remote.{FORK_REMOTE}.url={url}"),
            format!("remote.{FORK_REMOTE}.fetch=+refs/heads/*:refs/remotes/{FORK_REMOTE}/*"),
            format!("remote.pushDefault={FORK_REMOTE}"),
        ] {
            command.arg("-c").arg(setting);
        }
    }
    command.arg("--").arg(source).arg(destination);
    command
}

pub async fn head_branch(repo: &Path) -> Result<Option<BranchName>> {
    let head = queries::head(repo).await?;
    ensure!(head.reference.is_some(), "HEAD is detached");
    Ok(head.branch())
}

/// Plain ref and object queries must not use this: `^{commit}` changes
/// their meaning.
pub async fn resolve_commit(
    repo: &Path,
    rev: &str,
    run: impl AsyncFn(&Path, &[&str]) -> Result<String>,
) -> Result<CommitId> {
    let in_process = |repo: &gix::Repository, rev: &str| {
        refs::peeled_commit(repo, rev)?.with_context(|| format!("{rev} names no commit"))
    };
    let git = async |repo: &Path| resolve_commit_by_git(repo, rev, run).await;
    refs::read_revision(repo, rev, in_process, git).await
}

async fn resolve_commit_by_git(
    repo: &Path,
    rev: &str,
    run: impl AsyncFn(&Path, &[&str]) -> Result<String>,
) -> Result<CommitId> {
    Ok(run(
        repo,
        &["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
    )
    .await?
    .trim()
    .into())
}

pub async fn resolve_named_commit(
    repo: &Path,
    rev: &str,
    run: impl AsyncFn(&Path, &[&str]) -> Result<String>,
) -> Result<(CommitId, String)> {
    // Without `--verify`, which takes one revision, Git would print an
    // option-like argument back instead of resolving it.
    ensure!(!rev.starts_with('-'), "{rev} is not a revision");
    let in_process = |repo: &gix::Repository, rev: &str| {
        refs::named_commit(repo, rev)?.with_context(|| format!("{rev} names no commit"))
    };
    let git = async |repo: &Path| resolve_named_commit_by_git(repo, rev, run).await;
    refs::read_revision(repo, rev, in_process, git).await
}

async fn resolve_named_commit_by_git(
    repo: &Path,
    rev: &str,
    run: impl AsyncFn(&Path, &[&str]) -> Result<String>,
) -> Result<(CommitId, String)> {
    let peeled = format!("{rev}^{{commit}}");
    let output = run(repo, &["rev-parse", &peeled, "--symbolic-full-name", rev]).await?;
    // One revision prints its commit and at most its name; a range prints
    // its other end as well, and negates a revision with `^`.
    let lines: Vec<&str> = output.lines().collect();
    let (commit, name) = match lines[..] {
        [commit] => (commit, ""),
        [commit, name] if !name.starts_with('^') => (commit, name),
        _ => bail!("{rev} is not one revision"),
    };
    ensure!(
        !commit.is_empty() && commit.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{rev} is not a commit"
    );
    Ok((commit.into(), name.to_owned()))
}

pub async fn repair_worktrees(checkout: &Path, moved: &[PathBuf]) -> Result<()> {
    let mut command = isolated_command(checkout);
    command.args(["worktree", "repair", "--"]).args(moved);
    output(command).await?;
    Ok(())
}

#[cfg(test)]
use shoal_core::test_support;

#[cfg(test)]
mod tests;
#[cfg(test)]
shoal_core::prepare_test_process!();
