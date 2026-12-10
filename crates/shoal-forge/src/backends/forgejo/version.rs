use anyhow::{Context, Result};

use crate::transport::{
    account::Account,
    api::{Request, TransportRequests},
};
use shoal_forge_types::ForgeRepo;

const RERUNS_SINCE: u64 = 17;
const RUNS_JOBS_SINCE: u64 = 15;

pub(super) async fn reruns(repo: &ForgeRepo, account: &Account) -> Result<bool> {
    since(repo, account, RERUNS_SINCE).await
}

pub(super) async fn runs_jobs(repo: &ForgeRepo, account: &Account) -> Result<bool> {
    since(repo, account, RUNS_JOBS_SINCE).await
}

async fn since(repo: &ForgeRepo, account: &Account, release: u64) -> Result<bool> {
    let version = repo
        .send(account, &Request::get("version".into()))
        .await
        .context("read the forge's version")?;
    Ok(
        forgejo_release(version["version"].as_str().unwrap_or_default())
            .is_some_and(|running| running >= release),
    )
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

#[cfg(test)]
mod tests;
