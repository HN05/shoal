use anyhow::{Context as _, Result, ensure};
use shoal_core::repository::{self, Selector};
use shoal_daemon_base::gates::Gate;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    model::{Repository, Workspace},
    validate,
};
use shoal_store as store;
use shoal_store::repositories::{
    RegisteredRepositoryWriter, RepositoryKind, RepositoryState, StoredRepository,
};
use shoal_store::{Key, State, Write};

use crate::Repositories;

impl Repositories {
    /// The most recently used first.
    pub fn list(&self) -> Vec<Repository> {
        store::repositories(&self.store.state())
    }

    pub async fn repository(&self, selector: impl Into<Selector>) -> Result<Repository> {
        Ok(
            repository::select(&self.list(), selector, &shoal_git::origins())
                .await?
                .clone(),
        )
    }

    pub async fn rename(&self, selector: impl Into<Selector>, name: String) -> Result<Repository> {
        validate::repository_name(&name)?;
        let repo = self.repository(selector).await?;
        self.store
            .write(move |tx| {
                let state = tx.state();
                ensure!(
                    !(store::repositories(&state).iter())
                        .any(|other| other.id != repo.id && other.name.as_ref() == Some(&name)),
                    "repository name is already in use"
                );
                let mut repository = one(&state, &repo.id)?;
                repository.name = Some(name);
                write(tx, &repository)?;
                Ok(repository)
            })
            .await
    }

    pub async fn share(&self, selector: impl Into<Selector>, shared: bool) -> Result<Repository> {
        let repo = self.repository(selector).await?;
        self.record_origin(&repo.id).await;
        let repo = self.repository(&repo.id).await?;
        let url = match shared {
            true => Some((repo.origin.clone()).with_context(|| no_origin(repo.display_name()))?),
            false => None,
        };
        self.share_as(&repo.id, url).await
    }

    pub async fn ensure_shareable(&self, source: &Selector) -> Result<()> {
        if let Ok(source) = source.source() {
            shared_url(source, source).await?;
        }
        Ok(())
    }

    /// A shared repository stays until the user removes it, as removing it
    /// anywhere unshares it everywhere, so a contribution that becomes shared is
    /// no longer removed on its own.
    pub async fn share_as(&self, id: &RepositoryId, url: Option<String>) -> Result<Repository> {
        let id = id.clone();
        self.store
            .write(move |tx| {
                let mut repository = one(&tx.state(), &id)?;
                repository.contribution &= url.is_none();
                repository.shared_url = url;
                write(tx, &repository)?;
                Ok(repository)
            })
            .await
    }

    pub async fn ensure_available(&self, id: &RepositoryId) -> Result<()> {
        let state = self.store.state();
        ensure!(
            !store::repository_removing(&state, id),
            "repository {id} is being removed, or its removal is incomplete; retry shoal repo rm {id} --yes"
        );
        store::ensure_repository_not_moving(&state, id)
    }

    pub async fn lock(&self, selector: impl Into<Selector>) -> Result<(Repository, Gate)> {
        let repo = self.repository(selector).await?;
        let guard = self.gates.lock_git(&repo.id).await;
        // Removal may have completed or failed while this request waited.
        let repo = self.repository(&repo.id).await?;
        self.ensure_available(&repo.id).await?;
        Ok((repo, guard))
    }

    pub(crate) async fn worktrees(&self) -> Result<Vec<Workspace>> {
        let records = self.records.clone();
        (self.store)
            .read(move |db| records.spaces().worktrees(db))
            .await
    }

    pub async fn repository_workspaces(&self, id: &RepositoryId) -> Result<Vec<Workspace>> {
        let records = self.records.clone();
        let workspaces = (self.store)
            .read(move |db| records.spaces().workspaces(db))
            .await?;
        Ok((workspaces.into_iter())
            .filter(|workspace| workspace.repository_id() == id)
            .collect())
    }

    pub(crate) async fn repository_worktrees(&self, id: &RepositoryId) -> Result<Vec<Workspace>> {
        Ok((self.worktrees().await?.into_iter())
            .filter(|worktree| worktree.repository_id() == id)
            .collect())
    }
}

async fn shared_url(source: &str, name: &str) -> Result<String> {
    (shoal_git::origins().source_url(source).await?).with_context(|| no_origin(name))
}

fn no_origin(name: &str) -> String {
    format!(
        "{name} has no origin for other machines to clone it from; add one with git remote add origin <url>"
    )
}

#[cfg(test)]
mod tests;

pub(crate) fn one(state: &State, id: &RepositoryId) -> Result<Repository> {
    store::repository(state, id).with_context(|| format!("repository {id} is not registered"))
}

fn stored(state: &State, id: &RepositoryId) -> Result<StoredRepository> {
    (state.get::<RepositoryKind>(&Key::new(id.as_str())).cloned())
        .with_context(|| format!("repository {id} is not registered"))
}

pub(crate) fn register(tx: &Write<'_>, repository: &Repository) {
    tx.put(
        &RegisteredRepositoryWriter::new(),
        StoredRepository::registered(repository),
    );
}

pub(crate) fn write(tx: &Write<'_>, repository: &Repository) -> Result<()> {
    let stored = stored(&tx.state(), &repository.id)?;
    tx.put(
        &RegisteredRepositoryWriter::new(),
        stored.updated(repository),
    );
    Ok(())
}

/// Record the origin a read of the repository `id`'s checkout found,
/// unless the repository went meanwhile or records that origin already.
pub(crate) fn record_origin(tx: &Write<'_>, id: &RepositoryId, origin: Option<String>) {
    let state = tx.state();
    let Some(stored) = state.get::<RepositoryKind>(&Key::new(id.as_str())) else {
        return;
    };
    if stored.origin() != origin.as_deref() {
        tx.put(
            &RegisteredRepositoryWriter::new(),
            stored.with_origin(origin),
        );
    }
}

pub(crate) fn stand(tx: &Write<'_>, id: &RepositoryId, state: RepositoryState) -> Result<()> {
    let stored = stored(&tx.state(), id)?;
    tx.put(&RegisteredRepositoryWriter::new(), stored.standing(state));
    Ok(())
}

pub(crate) fn next_use(repositories: &[Repository]) -> i64 {
    (repositories.iter())
        .map(|repository| repository.last_used)
        .max()
        .unwrap_or(0)
        + 1
}

pub fn touch(tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
    let state = tx.state();
    let used = next_use(&store::repositories(&state));
    match store::repository(&state, id) {
        Some(mut repository) => {
            repository.last_used = used;
            write(tx, &repository)
        }
        None => Ok(()),
    }
}

pub(crate) fn settings_split(tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
    let stored = stored(&tx.state(), id)?;
    tx.put(
        &RegisteredRepositoryWriter::new(),
        stored.with_separate_settings(),
    );
    Ok(())
}
