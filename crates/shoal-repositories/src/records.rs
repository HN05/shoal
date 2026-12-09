//! The records of registered repositories.
use anyhow::{Context as _, Result, ensure};
use rusqlite::params;
use shoal_core::repository::{self, Selector};
use shoal_daemon_base::gates::Gate;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    model::{Repository, Workspace},
    validate,
};
use shoal_store as store;
use shoal_store::Write;

use crate::Repositories;

impl Repositories {
    /// Every registered repository, the most recently used first.
    pub async fn list(&self) -> Result<Vec<Repository>> {
        self.store.read(|db| all(db)).await
    }

    /// Resolve an ID, path, source URL, explicit name, derived name, or
    /// equivalent remote to a registered repository.
    pub async fn repository(&self, selector: impl Into<Selector>) -> Result<Repository> {
        Ok(
            repository::select(&self.list().await?, selector, &shoal_core::git::origins())
                .await?
                .clone(),
        )
    }

    /// Name the repository `selector` names, refusing a name another has.
    pub async fn rename(&self, selector: impl Into<Selector>, name: String) -> Result<Repository> {
        validate::repository_name(&name)?;
        let repo = self.repository(selector).await?;
        self.store
            .write(move |db| {
                ensure!(
                    !store::exists(
                        db,
                        "SELECT 1 FROM repositories WHERE name=?1 AND id<>?2",
                        params![name, repo.id]
                    )?,
                    "repository name is already in use"
                );
                db.execute(
                    "UPDATE repositories SET name=?2 WHERE id=?1",
                    params![repo.id, name],
                )?;
                one(db, &repo.id)
            })
            .await
    }

    /// Share the repository `selector` names with the other machines of the
    /// hub, under the URL of its origin, which they clone, or stop sharing
    /// it.
    pub async fn share(&self, selector: impl Into<Selector>, shared: bool) -> Result<Repository> {
        let repo = self.repository(selector).await?;
        let url = match shared {
            true => Some(shared_url(&repo.source, repo.display_name()).await?),
            false => None,
        };
        self.share_as(&repo.id, url).await
    }

    /// Refuse to register `source` as shared when it has no origin for the
    /// other machines of the hub to clone it from.
    pub async fn ensure_shareable(&self, source: &Selector) -> Result<()> {
        if let Ok(source) = source.source() {
            shared_url(source, source).await?;
        }
        Ok(())
    }

    /// Record that the repository `id` is shared under the clone URL `url`,
    /// or with none, that it is not. A shared repository stays until the
    /// user removes it, as removing it anywhere unshares it everywhere, so
    /// a contribution that becomes shared is no longer removed on its own.
    pub async fn share_as(&self, id: &RepositoryId, url: Option<String>) -> Result<Repository> {
        let id = id.clone();
        self.store
            .write(move |db| {
                let mut repository = one(db, &id)?;
                repository.contribution &= url.is_none();
                repository.shared_url = url;
                write(db, &repository)?;
                Ok(repository)
            })
            .await
    }

    /// Refuse the repository `id` while a removal or move of it is under
    /// way or unfinished.
    pub async fn ensure_available(&self, id: &RepositoryId) -> Result<()> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                ensure!(
                    !store::repository_removing(db, &id)?,
                    "repository {id} is being removed, or its removal is incomplete; retry shoal repo rm {id} --yes"
                );
                store::ensure_repository_not_moving(db, &id)?;
                Ok(())
            })
            .await
    }

    /// The repository `selector` names with its Git gate held, once it is
    /// available.
    pub async fn lock(&self, selector: impl Into<Selector>) -> Result<(Repository, Gate)> {
        let repo = self.repository(selector).await?;
        let guard = self.gates.lock_git(&repo.id).await;
        // Removal may have completed or failed while this request waited.
        let repo = self.repository(&repo.id).await?;
        self.ensure_available(&repo.id).await?;
        Ok((repo, guard))
    }

    /// Every workspace, as their records stand.
    pub(crate) async fn workspaces(&self) -> Result<Vec<Workspace>> {
        let records = self.records.clone();
        self.store
            .read(move |db| records.spaces().workspaces(db))
            .await
    }

    /// The workspaces of the repository `id`.
    pub async fn repository_workspaces(&self, id: &RepositoryId) -> Result<Vec<Workspace>> {
        Ok((self.workspaces().await?.into_iter())
            .filter(|workspace| workspace.repository_id() == id)
            .collect())
    }
}

/// The URL of the origin of `source`, the repository `name`, which the
/// other machines of the hub clone it from.
async fn shared_url(source: &str, name: &str) -> Result<String> {
    (shoal_core::git::origins().source_url(source).await?).with_context(|| {
        format!(
            "{name} has no origin for other machines to clone it from; add one with git remote add origin <url>"
        )
    })
}

#[cfg(test)]
mod tests;

/// Every registered repository, the most recently used first.
pub fn all(db: &rusqlite::Connection) -> Result<Vec<Repository>> {
    Ok(store::repositories(db)?)
}

/// The registered repository `id`.
pub(crate) fn one(db: &rusqlite::Connection, id: &RepositoryId) -> Result<Repository> {
    Ok(db.query_row(
        &format!(
            "SELECT {} FROM repositories WHERE id=?1",
            store::REPOSITORY_COLUMNS
        ),
        [id],
        store::repository,
    )?)
}

/// Write the registered `repository` as it stands, under its ID.
pub(crate) fn write(tx: &Write<'_>, repository: &Repository) -> Result<()> {
    tx.execute(
        "UPDATE repositories SET path=?2,contribution=?3,record=?4 WHERE id=?1",
        params![
            repository.id,
            repository
                .path
                .to_str()
                .context("repository path is not UTF-8")?,
            repository.contribution,
            store::repository_record(repository)
        ],
    )?;
    Ok(())
}

/// The use count above every registered repository's, which the
/// repository used next takes.
pub(crate) fn next_use(repositories: &[Repository]) -> i64 {
    (repositories.iter())
        .map(|repository| repository.last_used)
        .max()
        .unwrap_or(0)
        + 1
}

/// Record that the repository `id` was used last, as a space created there
/// makes it.
pub fn touch(tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
    let repositories = all(tx)?;
    let used = next_use(&repositories);
    let Some(mut repository) = repositories
        .into_iter()
        .find(|repository| repository.id == *id)
    else {
        return Ok(());
    };
    repository.last_used = used;
    write(tx, &repository)
}
