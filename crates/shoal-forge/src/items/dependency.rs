use anyhow::{Result, bail};

use crate::transport::account::Account;
use shoal_forge_types::{
    ForgeRepo,
    activity::view::{DependentItem, IssueDependencies},
    backends::ForgeKind,
    items::{
        dependency::{Dependency, Recorded, Unrecordable},
        link::LinkKind,
        reference::ItemRef,
    },
    numbers::IssueNumber,
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Dependencies {
    fn blocking_kinds(&self) -> &'static [LinkKind] {
        &[]
    }

    async fn list_dependencies(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        Ok(Vec::new())
    }

    async fn list_blocked(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        Ok(Vec::new())
    }

    async fn list_dependents(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<(Vec<Listed>, Vec<Listed>)> {
        let (blocked_by, blocks) = tokio::join!(
            self.list_dependencies(repo, account, number),
            self.list_blocked(repo, account, number)
        );
        Ok((blocked_by?, blocks?))
    }

    async fn add_dependency(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: IssueNumber,
        _blocker: &ItemRef,
    ) -> Result<Result<(), Unrecordable>> {
        Ok(Err(Unrecordable::Forge))
    }

    async fn remove_dependency(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: IssueNumber,
        _dependency: &Dependency,
    ) -> Result<()> {
        bail!("the forge records no issue dependencies")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub path: String,
    pub kind: LinkKind,
    pub number: u64,
    pub title: String,
    pub open: bool,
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

    fn item(self, repo: &ForgeRepo) -> Result<DependentItem> {
        Ok(DependentItem {
            url: item_on(repo, &self.path, self.kind, self.number)?,
            title: self.title,
            open: self.open,
        })
    }
}

#[shoal_forge_derive::extension(pub DependencyRequests)]
impl ForgeRepo {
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

    pub async fn issue_dependents(
        &self,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Option<IssueDependencies>> {
        if self.kind().blocking_kinds().is_empty() {
            return Ok(None);
        }
        let forge = self.kind();
        let (blocked_by, blocks) = forge.list_dependents(self, account, number).await?;
        let items = |listed: Vec<Listed>| -> Result<Vec<DependentItem>> {
            (listed.into_iter())
                .map(|listed| listed.item(self))
                .collect()
        };
        Ok(Some(IssueDependencies {
            blocked_by: items(blocked_by)?,
            blocks: items(blocks)?,
        }))
    }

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

    pub async fn add_issue_dependency(
        &self,
        account: &Account,
        number: IssueNumber,
        blocker: &ItemRef,
    ) -> Result<Result<Recorded, Unrecordable>> {
        let kinds = self.kind().blocking_kinds();
        let blocker = match recordable(self, kinds, blocker)? {
            Ok(blocker) => blocker,
            Err(refusal) => return Ok(Err(refusal)),
        };
        // A forge may fail a second copy, or keep it, so an existing one is left
        // as it is.
        let existing = self.issue_dependencies(account, number).await?;
        if (existing.iter()).any(|dependency| same_item(&dependency.blocker, &blocker)) {
            return Ok(Ok(Recorded::Existing));
        }
        let added = (self.kind())
            .add_dependency(self, account, number, &blocker)
            .await?;
        Ok(added.map(|()| Recorded::Added))
    }

    pub async fn remove_issue_dependency(
        &self,
        account: &Account,
        number: IssueNumber,
        dependency: &Dependency,
    ) -> Result<()> {
        (self.kind())
            .remove_dependency(self, account, number, dependency)
            .await
    }
}

fn recordable(
    repo: &ForgeRepo,
    kinds: &[LinkKind],
    blocker: &ItemRef,
) -> Result<Result<ItemRef, Unrecordable>> {
    let blocking = blocker.repository();
    if kinds.is_empty() {
        return Ok(Err(Unrecordable::Forge));
    }
    if !blocking.host.eq_ignore_ascii_case(&repo.host) {
        return Ok(Err(Unrecordable::OtherForge));
    }
    if !kinds.contains(&blocker.kind()) {
        return Ok(Err(Unrecordable::Kind(blocker.kind())));
    }
    // The blocker's URL may have left its forge to a guess, which the issue's
    // repository settles.
    let number = blocker.number().get();
    Ok(Ok(item_on(repo, &blocking.path, blocker.kind(), number)?))
}

fn item_on(repo: &ForgeRepo, path: &str, kind: LinkKind, number: u64) -> Result<ItemRef> {
    let host = repo.host.clone();
    let repository = ForgeRepo::on(repo.kind(), host, path, repo.web_scheme())?;
    ItemRef::numbered(&repository, kind, number)
}

/// Forges match repository paths in any letter case.
fn same_item(a: &ItemRef, b: &ItemRef) -> bool {
    a.url().eq_ignore_ascii_case(b.url())
}

#[cfg(test)]
mod tests;
