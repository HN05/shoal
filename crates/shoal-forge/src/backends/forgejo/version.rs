use anyhow::{Context, Result};

use crate::transport::{
    account::Account,
    api::{Request, TransportRequests},
};
use shoal_forge_types::ForgeRepo;

const RERUNS_SINCE: u64 = 17;
const RUNS_JOBS_SINCE: u64 = 15;
const EXCLUSIVE_LABELS_SINCE: (u64, u64) = (1, 19);

pub(super) async fn reruns(repo: &ForgeRepo, account: &Account) -> Result<bool> {
    since(repo, account, RERUNS_SINCE).await
}

pub(super) async fn runs_jobs(repo: &ForgeRepo, account: &Account) -> Result<bool> {
    since(repo, account, RUNS_JOBS_SINCE).await
}

pub(super) async fn exclusive_labels(repo: &ForgeRepo, account: &Account) -> Result<bool> {
    let version = read(repo, account).await?;
    Ok(gitea_api(&version).is_some_and(|api| api >= EXCLUSIVE_LABELS_SINCE))
}

async fn since(repo: &ForgeRepo, account: &Account, release: u64) -> Result<bool> {
    let version = read(repo, account).await?;
    Ok(forgejo_release(&version).is_some_and(|running| running >= release))
}

async fn read(repo: &ForgeRepo, account: &Account) -> Result<String> {
    let version = repo
        .send(account, &Request::get("version".into()))
        .await
        .context("read the forge's version")?;
    Ok(version["version"].as_str().unwrap_or_default().to_owned())
}

/// Forgejo names the Gitea version it stays compatible with after the `+`,
/// as in `17.0.1+gitea-1.22.0`, which Gitea's own versions lack.
fn forgejo_release(version: &str) -> Option<u64> {
    let (release, build) = version.split_once('+')?;
    if !build.starts_with("gitea-") {
        return None;
    }
    release.split(['.', '-']).next()?.parse().ok()
}

/// The Gitea release whose API the server serves: Forgejo's after the `+`,
/// and Gitea's own before any build metadata.
fn gitea_api(version: &str) -> Option<(u64, u64)> {
    let api = match version.split_once('+') {
        Some((_, build)) if build.starts_with("gitea-") => &build["gitea-".len()..],
        Some((release, _)) => release,
        None => version,
    };
    let mut parts = api.split(['.', '-']);
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

#[cfg(test)]
mod tests;
