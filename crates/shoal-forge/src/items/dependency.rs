//! An issue's "blocked by" dependencies: listing, adding and removing them.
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

/// How the forge records the items that block an issue.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Dependencies {
    /// The kinds of item the forge records as blocking an issue; none where
    /// it records no dependencies.
    fn blocking_kinds(&self) -> &'static [LinkKind] {
        &[]
    }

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

    /// The items the forge records issue `number` as blocking, open and
    /// closed.
    async fn list_blocked(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        Ok(Vec::new())
    }

    /// The items the forge records as blocking issue `number`, then those
    /// it blocks.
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

    /// Record that `blocker`, of a kind among the blocking kinds and on the
    /// forge's host, blocks issue `number`, or say why the forge refuses.
    async fn add_dependency(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: IssueNumber,
        _blocker: &ItemRef,
    ) -> Result<Result<(), Unrecordable>> {
        Ok(Err(Unrecordable::Forge))
    }

    /// Remove `dependency` of issue `number`, as the forge listed it.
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

/// An item at the other end of a dependency as the forge lists it, before
/// it is named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    /// The path of the item's repository, on the issue's host.
    pub path: String,
    pub kind: LinkKind,
    pub number: u64,
    pub title: String,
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

    fn item(self, repo: &ForgeRepo) -> Result<DependentItem> {
        Ok(DependentItem {
            url: item_on(repo, &self.path, self.kind, self.number)?,
            title: self.title,
            open: self.open,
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

    /// The items the forge records as blocking issue `number`, and those
    /// it blocks, with their titles; none where the forge records no
    /// dependencies.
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

    /// Record that `blocker`, an issue or PR, blocks issue `number`, unless
    /// the forge records that already, or say why the forge cannot.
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
        // A forge may fail a second copy, or keep it, so an existing one is
        // left as it is.
        let existing = self.issue_dependencies(account, number).await?;
        if (existing.iter()).any(|dependency| same_item(&dependency.blocker, &blocker)) {
            return Ok(Ok(Recorded::Existing));
        }
        let added = (self.kind())
            .add_dependency(self, account, number, &blocker)
            .await?;
        Ok(added.map(|()| Recorded::Added))
    }

    /// Remove `dependency` of issue `number`, as
    /// [`DependencyRequests::issue_dependencies`] listed it.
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

/// `blocker` as an item of `repo`'s forge, when that forge records an item
/// of its kind, among `kinds`, as blocking one of `repo`'s issues; else why
/// it cannot.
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
    // The blocker's URL may have left its forge to a guess, which the
    // issue's repository settles.
    let number = blocker.number().get();
    Ok(Ok(item_on(repo, &blocking.path, blocker.kind(), number)?))
}

/// The `kind` item `number` of the repository at `path` on `repo`'s forge.
fn item_on(repo: &ForgeRepo, path: &str, kind: LinkKind, number: u64) -> Result<ItemRef> {
    let host = repo.host.clone();
    let repository = ForgeRepo::on(repo.kind(), host, path, repo.web_scheme())?;
    ItemRef::numbered(&repository, kind, number)
}

/// Whether `a` and `b` name the same item; forges match repository paths in
/// any letter case.
fn same_item(a: &ItemRef, b: &ItemRef) -> bool {
    a.url().eq_ignore_ascii_case(b.url())
}

#[cfg(test)]
mod tests;
