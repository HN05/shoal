use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result};
use shoal_refs::{BranchName, CommitId};
use uuid::Uuid;

use super::{FETCH_SAFE_ARGS, resolve_commit};

/// Keep a unique ref alive for the whole operation, then delete it even when
/// fetching, resolving, or consuming it fails. The operation's error wins over
/// a cleanup error. As with subprocess cancellation, dropping this future does
/// not run asynchronous cleanup.
pub async fn with_temporary_ref<T>(
    repo: &Path,
    namespace: &str,
    run: impl AsyncFn(&Path, &[&str]) -> Result<String>,
    operation: impl AsyncFnOnce(&str) -> Result<T>,
) -> Result<T> {
    let reference = format!("refs/shoal/{namespace}/{}", Uuid::new_v4());
    let result = operation(&reference).await;
    let cleanup = run(repo, &["update-ref", "-d", &reference]).await;
    let value = result?;
    cleanup.context("could not remove temporary fetch ref")?;
    Ok(value)
}

/// `destination` is a ref that `with_temporary_ref` owns.
pub async fn fetch_commit(
    repo: &Path,
    remote: &str,
    source: &str,
    destination: &str,
    run: impl AsyncFn(&Path, &[&str]) -> Result<String>,
) -> Result<CommitId> {
    let refspec = format!("{source}:{destination}");
    let mut args = FETCH_SAFE_ARGS.to_vec();
    args.extend(["--", remote, &refspec]);
    run(repo, &args).await?;
    resolve_commit(repo, destination, run).await
}

/// Refresh the configured tracking refs of a remote, deleting those whose
/// branch the remote no longer has: a stale ref would count commits as pushed
/// that exist only locally.
pub async fn remote(repo: &Path, remote: &str) -> Result<String> {
    super::run_isolated(
        repo,
        &[FETCH_SAFE_ARGS, &["--prune", "--", remote]].concat(),
    )
    .await
}

pub async fn configured_branch(repo: &Path, remote: &str, branch: &BranchName) -> Result<String> {
    let tracking = super::remote_ref(remote, branch.as_str());
    let refspec = format!("+{}:{tracking}", super::local_ref(branch));
    super::run_isolated(repo, &[FETCH_SAFE_ARGS, &["--", remote, &refspec]].concat()).await?;
    Ok(tracking)
}

pub async fn materialize_branch(repo: &Path, remote: &str, branch: &BranchName) -> Result<String> {
    let tracking = super::remote_ref(remote, branch.as_str());
    super::run_isolated(
        repo,
        &[
            &["-c", "fetch.prune=false"][..],
            FETCH_SAFE_ARGS,
            &[
                "--refmap=",
                "--",
                remote,
                &format!("+{}:{tracking}", super::local_ref(branch)),
            ],
        ]
        .concat(),
    )
    .await?;
    Ok(tracking)
}

pub async fn with_tags(repo: &Path, remote: &str) -> Result<()> {
    let args = [FETCH_SAFE_ARGS, &["--prune", "--tags", "--", remote]].concat();
    // `--tags` after `--no-tags` wins.
    super::run_isolated(repo, &args).await.map(drop)
}

pub async fn reference(repo: &Path, remote: &str, reference: &str) -> Result<CommitId> {
    with_temporary_ref(repo, "pull", super::run_isolated, async |fetched| {
        fetch_commit(repo, remote, reference, fetched, super::run_isolated).await
    })
    .await
    .with_context(|| format!("could not fetch {reference} from {remote}"))
}

/// The tip of `branch` on the remote it pushes to, fetched into `repo`;
/// none while that remote lacks the branch.
pub async fn pushed_branch(repo: &Path, branch: &BranchName) -> Result<Option<CommitId>> {
    let target = super::push_target(repo, branch).await?;
    let pushed_to = (super::remote_push_urls(repo, &target.remote).await?)
        .into_iter()
        .next()
        .with_context(|| format!("remote {} has no push URL", target.remote))?;
    let reference = super::local_ref(&target.branch);
    let listing = [
        "ls-remote",
        "--heads",
        "--",
        pushed_to.as_str(),
        reference.as_str(),
    ];
    if super::run_isolated(repo, &listing).await?.trim().is_empty() {
        return Ok(None);
    }
    self::reference(repo, &pushed_to, &reference)
        .await
        .map(Some)
}

pub async fn review_branch(repo: &Path, branch: &BranchName) -> Result<String> {
    let tracking = super::remote_ref("origin", branch.as_str());
    super::run(
        repo,
        &[
            FETCH_SAFE_ARGS,
            &[
                "--refmap=",
                "--",
                "origin",
                &format!("+{}:{tracking}", super::local_ref(branch)),
            ],
        ]
        .concat(),
    )
    .await?;
    Ok(tracking)
}

/// Fetches `references`, full ref names, from `remote` in one fetch, which
/// reads them all at one moment, and gives the commit of each the remote has.
/// A ref the remote lacks is left out rather than failing the fetch.
pub async fn references(
    repo: &Path,
    remote: &str,
    references: &[String],
) -> Result<BTreeMap<String, CommitId>> {
    let namespace = format!("refs/shoal/fetched/{}", Uuid::new_v4());
    let fetched = fetch_into(repo, remote, references, &namespace).await;
    let listed = super::run_isolated(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            &namespace,
        ],
    )
    .await;
    let deletions: String = (listed.as_deref().unwrap_or_default().lines())
        .filter_map(|line| Some(format!("delete {}\n", line.split_once(' ')?.0)))
        .collect();
    let cleanup = run_with_input(repo, &["update-ref", "--stdin"], deletions).await;
    fetched?;
    cleanup.context("could not remove temporary fetch refs")?;
    let listed = listed?;
    let found: BTreeMap<&str, &str> = (listed.lines())
        .filter_map(|line| line.split_once(' '))
        .collect();
    Ok((references.iter().enumerate())
        .filter_map(|(index, reference)| {
            let commit = found.get(format!("{namespace}/{index}/ref").as_str())?;
            Some((reference.clone(), CommitId::from(*commit)))
        })
        .collect())
}

/// A pattern's `*` may match nothing, so `<ref>*` takes the ref when the
/// remote has it and matches nothing otherwise, where the ref alone would fail
/// the fetch. It also takes refs that merely start with the name, which land
/// beside the one read.
async fn fetch_into(
    repo: &Path,
    remote: &str,
    references: &[String],
    namespace: &str,
) -> Result<()> {
    let refspecs: Vec<String> = (references.iter().enumerate())
        .map(|(index, reference)| format!("+{reference}*:{namespace}/{index}/ref*"))
        .collect();
    let mut args = FETCH_SAFE_ARGS.to_vec();
    args.extend(["--refmap=", "--", remote]);
    args.extend(refspecs.iter().map(String::as_str));
    super::run_isolated(repo, &args).await.map(drop)
}

async fn run_with_input(repo: &Path, args: &[&str], input: String) -> Result<()> {
    let mut command = super::isolated_command(repo);
    command.args(args);
    crate::bounded(command)
        .input(input)
        .checked()
        .await
        .map(drop)
}

#[cfg(test)]
mod tests;
