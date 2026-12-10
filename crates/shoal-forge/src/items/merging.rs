use anyhow::{Context, Result};
use serde_json::Value;
use shoal_refs::{BranchName, CommitId};

use crate::{
    MERGED_HINT, capability,
    items::{
        ItemShapes,
        item::{ItemRequests, ItemSteps},
        revert::NewRevert,
    },
    transport::{
        account::Account,
        api::{Request, TransportRequests},
        backend::LoginHint,
    },
};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    capability::{Capability, Supports},
    items::{
        action::{MergeMethod, UpdateMethod},
        item::{Current, ItemState},
        link::ItemKind,
    },
    numbers::PullNumber,
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Merging: Supports {
    /// Only commits the merged PR lists can authorize cleanup, including squash
    /// and rebase merges, so changed output fails closed.
    async fn merged_commits(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Option<Vec<CommitId>>> {
        merged_pull_commits(repo, account, number)
            .await
            .context(MERGED_HINT.trim_start_matches("; ").to_owned())
    }

    async fn behind(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: PullNumber,
    ) -> Result<Option<u64>> {
        Ok(None)
    }

    async fn prepare_merge(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _current: &mut Current,
    ) -> Result<()> {
        Ok(())
    }

    fn merge(
        &self,
        repo: &ForgeRepo,
        current: &Current,
        method: Option<MergeMethod>,
        message: Option<&str>,
        delete_branch: bool,
    ) -> Result<Vec<Request>>;

    fn auto_merge(
        &self,
        repo: &ForgeRepo,
        current: &Current,
        method: Option<MergeMethod>,
        message: Option<&str>,
        delete_branch: bool,
    ) -> Result<Vec<Request>>;

    fn cancel_auto_merge(&self, repo: &ForgeRepo, current: &Current) -> Result<Vec<Request>>;

    fn update_branch(
        &self,
        repo: &ForgeRepo,
        current: &Current,
        method: UpdateMethod,
    ) -> Result<Vec<Request>>;

    async fn revert(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _current: &Current,
        _revert: &NewRevert,
    ) -> Result<(PullNumber, BranchName)> {
        Err(capability::unsupported(self, Capability::RevertPrs))
    }
}

pub(crate) fn subject_and_body(message: &str) -> (&str, &str) {
    let message = message.trim();
    let (subject, body) = message.split_once('\n').unwrap_or((message, ""));
    (subject.trim_end(), body.trim())
}

async fn merged_pull_commits(
    repo: &ForgeRepo,
    account: &Account,
    number: PullNumber,
) -> Result<Option<Vec<CommitId>>> {
    let pull = (repo.read(account, ItemKind::Pr, number.get()).await).hint_login(&repo.kind())?;
    if pull.item.state != ItemState::Merged {
        return Ok(None);
    }
    let endpoint = format!("{}/commits", repo.item_endpoint(ItemKind::Pr, number.get()));
    let commits = (repo.pages(account, &endpoint).await).hint_login(&repo.kind())?;
    commit_shas(&commits, repo.kind().commit_field()).map(Some)
}

/// Anything but a full commit ID is refused, so cleanup never matches a
/// prefix.
pub(crate) fn commit_shas(commits: &[Value], field: &str) -> Result<Vec<CommitId>> {
    commits
        .iter()
        .map(|commit| {
            commit[field]
                .as_str()
                .filter(|sha| sha.len() == 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
                .map(CommitId::from)
                .context("PR commit has no full commit ID")
        })
        .collect()
}

#[cfg(test)]
mod tests;
