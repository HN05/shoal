use anyhow::Result;
use futures_util::future::{BoxFuture, FutureExt as _};
use futures_util::{StreamExt as _, TryStreamExt as _, stream};

use crate::{items::item::ItemRequests, transport::account::Account};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    items::{
        link::{ItemKind, LinkKind},
        reference::ItemRef,
    },
    numbers::IssueNumber,
};

pub(crate) mod section;

/// A forge without native sub-issues keeps them in the parent's
/// `## Sub-issues` section, and finds a parent among the issues whose bodies
/// reference its child.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait SubIssues {
    async fn list_sub_issues(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<ItemRef>> {
        let parent = repo.read(account, ItemKind::Issue, number.get()).await?;
        Ok(section::listed(repo, &parent.body))
    }

    async fn list_parents(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<ItemRef>> {
        let issue = ItemRef::numbered(repo, LinkKind::Issue, number.get())?;
        let referencing = self.referencing_issues(repo, account, number).await?;
        let candidates: Vec<ItemRef> = (referencing.into_iter())
            .filter(|candidate| !section::same(candidate, &issue))
            .collect();
        // Boxed, each read is a `Send` future the daemon's tasks can hold.
        let reads: Vec<BoxFuture<'_, Result<bool>>> = (candidates.iter())
            .map(|candidate| lists_sub_issue(account, candidate, &issue).boxed())
            .collect();
        let lists: Vec<bool> = stream::iter(reads)
            .buffered(CONCURRENT_READS)
            .try_collect()
            .await?;
        Ok((candidates.into_iter().zip(lists))
            .filter_map(|(candidate, lists)| lists.then_some(candidate))
            .collect())
    }

    /// The issues whose bodies the forge records as referencing the issue
    /// `number`, among which its parents are.
    async fn referencing_issues(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: IssueNumber,
    ) -> Result<Vec<ItemRef>> {
        Ok(Vec::new())
    }
}

const CONCURRENT_READS: usize = 8;

async fn lists_sub_issue(account: &Account, parent: &ItemRef, issue: &ItemRef) -> Result<bool> {
    let repo = parent.repository();
    let read = repo.read(account, ItemKind::Issue, parent.number().get());
    Ok(section::lists(repo, &read.await?.body, issue))
}

#[shoal_forge_derive::extension(pub SubIssueRequests)]
impl ForgeRepo {
    /// The sub-issues of the issue `number`, as the forge records them.
    pub async fn sub_issues(&self, account: &Account, number: IssueNumber) -> Result<Vec<ItemRef>> {
        self.kind().list_sub_issues(self, account, number).await
    }

    /// The issues whose sub-issue the issue `number` is: at most one on a
    /// forge with native sub-issues, and each whose section lists it
    /// elsewhere.
    pub async fn parent_issues(
        &self,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<ItemRef>> {
        self.kind().list_parents(self, account, number).await
    }
}

#[cfg(test)]
mod tests;
