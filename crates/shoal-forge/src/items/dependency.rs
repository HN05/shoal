//! An issue's "blocked by" dependencies: listing them.
use anyhow::Result;

use crate::transport::account::Account;
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    items::{dependency::Dependency, link::LinkKind, reference::ItemRef},
    numbers::IssueNumber,
};

/// How the forge records the items that block an issue.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Dependencies {
    /// The items the forge records as blocking issue `number`, open and
    /// closed.
    async fn list_dependencies(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        Ok(Vec::new())
    }
}

/// A dependency as the forge lists it, before its blocker is named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    /// The path of the blocker's repository, on the issue's host.
    pub path: String,
    pub kind: LinkKind,
    pub number: u64,
    pub open: bool,
    /// What [`Dependency::id`] holds.
    pub id: Option<u64>,
}

impl Listed {
    fn dependency(self, repo: &ForgeRepo) -> Result<Dependency> {
        Ok(Dependency {
            blocker: item_on(repo, &self.path, self.kind, self.number)?,
            open: self.open,
            id: self.id,
        })
    }
}

/// Recording which items block an issue.
#[shoal_forge_derive::extension(pub DependencyRequests)]
impl ForgeRepo {
    /// The items the forge records as blocking issue `number`, open and
    /// closed, with what removing each takes.
    pub async fn issue_dependencies(
        &self,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<Dependency>> {
        let listed = self.kind().list_dependencies(self, account, number).await?;
        (listed.into_iter())
            .map(|listed| listed.dependency(self))
            .collect()
    }

    /// The open items the forge records as blocking issue `number`.
    pub async fn open_issue_blockers(
        &self,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<ItemRef>> {
        let dependencies = self.issue_dependencies(account, number).await?;
        Ok((dependencies.into_iter())
            .filter(|dependency| dependency.open)
            .map(|dependency| dependency.blocker)
            .collect())
    }
}

/// The `kind` item `number` of the repository at `path` on `repo`'s forge.
fn item_on(repo: &ForgeRepo, path: &str, kind: LinkKind, number: u64) -> Result<ItemRef> {
    let host = repo.host.clone();
    let repository = ForgeRepo::on(repo.kind(), host, path, repo.web_scheme())?;
    ItemRef::numbered(&repository, kind, number)
}

#[cfg(test)]
mod tests;
