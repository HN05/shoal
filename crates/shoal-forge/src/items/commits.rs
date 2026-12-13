use anyhow::{Context, Result};
use serde_json::Value;
use shoal_forge_types::{
    ForgeRepo,
    activity::view::{ListedCommits, PrCommit},
    backends::ForgeKind,
    items::link::ItemKind,
    numbers::PullNumber,
};
use shoal_refs::CommitId;

use crate::{
    items::{ItemShapes, Items, item::ItemSteps},
    transport::{account::Account, api::TransportRequests, backend::LoginHint},
};

#[shoal_forge_derive::extension(pub CommitRequests)]
impl ForgeRepo {
    pub(crate) async fn pull_commits(
        &self,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<PrCommit>> {
        let forge = self.kind();
        let pull = self.item_endpoint(ItemKind::Pr, number.get());
        let endpoint = format!("{pull}/{}", forge.pull_commits_path());
        let entries = self.pages(account, &endpoint).await.hint_login(&forge)?;
        entries
            .iter()
            .map(|entry| forge.pull_commit(entry))
            .collect()
    }

    /// The commits of the PR `number`, oldest first, whichever order its
    /// forge lists them in.
    pub async fn listed_pull_commits(
        &self,
        account: &Account,
        number: PullNumber,
    ) -> Result<ListedCommits> {
        let commits = self.pull_commits(account, number).await?;
        Ok(listed(self.kind(), commits))
    }

    pub(crate) async fn pull_commit_ids(
        &self,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<CommitId>> {
        let commits = self.pull_commits(account, number).await?;
        Ok(commits.into_iter().map(|commit| commit.id).collect())
    }
}

fn listed(forge: ForgeKind, mut commits: Vec<PrCommit>) -> ListedCommits {
    if forge.pull_commits_newest_first() {
        commits.reverse();
    }
    let limit = (forge.pull_commit_limit()).filter(|&limit| commits.len() == limit);
    ListedCommits { commits, limit }
}

pub(crate) fn pr_commit(id: &Value, message: &Value, author: &str) -> Result<PrCommit> {
    let id = id
        .as_str()
        .filter(|sha| sha.len() == 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .context("PR commit has no full commit ID")?;
    let message = message.as_str().unwrap_or_default();
    Ok(PrCommit {
        id: id.into(),
        subject: message.lines().next().unwrap_or_default().to_owned(),
        author: author.to_owned(),
    })
}

#[cfg(test)]
mod tests;
