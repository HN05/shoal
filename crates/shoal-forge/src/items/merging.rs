use anyhow::{Context, Result};
use shoal_refs::{BranchName, CommitId};

use crate::{
    MERGED_HINT,
    capability::{self, CapabilityRequests},
    items::{commits::CommitRequests, item::ItemRequests, revert::NewRevert},
    transport::{account::Account, api::Request, backend::LoginHint},
};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    capability::{Capability, Supports},
    items::{
        action::{MergeMethod, UpdateMethod},
        item::{Current, ItemState},
        link::ItemKind,
        merging::MergeRules,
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

    /// Records `number` as merged at `commit`, which its base branch already
    /// holds, without merging anything.
    async fn mark_merged(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: PullNumber,
        _commit: &CommitId,
    ) -> Result<()> {
        Err(capability::unsupported(self, Capability::MarkMerged))
    }

    async fn merge_rules(&self, _repo: &ForgeRepo, _account: &Account) -> Result<MergeRules> {
        Err(capability::unsupported(self, Capability::MarkMerged))
    }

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

#[shoal_forge_derive::extension(pub MergeRequests, pub(crate) MergeSteps)]
impl ForgeRepo {
    pub async fn mark_merged(
        &self,
        account: &Account,
        number: PullNumber,
        commit: &CommitId,
    ) -> Result<()> {
        self.require(Capability::MarkMerged)?;
        let Err(error) = self.kind().mark_merged(self, account, number, commit).await else {
            return Ok(());
        };
        // A retry after a lost answer finds the PR merged, which Forgejo
        // refuses without saying so.
        if self
            .merged_at(account, number, commit)
            .await
            .unwrap_or(false)
        {
            return Ok(());
        }
        Err(error.context(format!(
            "could not mark {} merged at {commit}",
            number.selector()
        )))
    }

    pub async fn merge_rules(&self, account: &Account) -> Result<MergeRules> {
        self.require(Capability::MarkMerged)?;
        let rules = self.kind().merge_rules(self, account).await;
        rules.context("could not read the repository's merge settings")
    }

    async fn merged_at(
        &self,
        account: &Account,
        number: PullNumber,
        commit: &CommitId,
    ) -> Result<bool> {
        let pull = self.read(account, ItemKind::Pr, number.get()).await?;
        Ok(pull.item.state == ItemState::Merged && pull.merge_commit.as_ref() == Some(commit))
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
    repo.pull_commit_ids(account, number).await.map(Some)
}

#[cfg(test)]
mod tests;
