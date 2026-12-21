//! The records of registered repositories.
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
    /// Every registered repository, the most recently used first.
    pub fn list(&self) -> Vec<Repository> {
        store::repositories(&self.store.state())
    }

    /// Resolve an ID, path, source URL, explicit name, derived name, or
    /// equivalent remote to a registered repository.
    pub async fn repository(&self, selector: impl Into<Selector>) -> Result<Repository> {
        Ok(
            repository::select(&self.list(), selector, &shoal_git::origins())
                .await?
                .clone(),
        )
    }

    /// Name the repository `selector` names, refusing a name another has.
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
            .write(move |tx| {
                let mut repository = one(&tx.state(), &id)?;
                repository.contribution &= url.is_none();
                repository.shared_url = url;
                write(tx, &repository)?;
                Ok(repository)
            })
            .await
    }

    /// Refuse the repository `id` while a removal or move of it is under
    /// way or unfinished.
    pub async fn ensure_available(&self, id: &RepositoryId) -> Result<()> {
        let state = self.store.state();
        ensure!(
            !store::repository_removing(&state, id),
            "repository {id} is being removed, or its removal is incomplete; retry shoal repo rm {id} --yes"
        );
        store::ensure_repository_not_moving(&state, id)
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

    /// Every worktree, as their records stand, whether a space works in it
    /// or only holds it.
    pub(crate) async fn worktrees(&self) -> Result<Vec<Workspace>> {
        let records = self.records.clone();
        (self.store)
            .read(move |db| records.spaces().worktrees(db))
            .await
    }

    /// The workspaces of the repository `id`, each as the space working in
    /// it acts in it.
    pub async fn repository_workspaces(&self, id: &RepositoryId) -> Result<Vec<Workspace>> {
        let records = self.records.clone();
        let workspaces = (self.store)
            .read(move |db| records.spaces().workspaces(db))
            .await?;
        Ok((workspaces.into_iter())
            .filter(|workspace| workspace.repository_id() == id)
            .collect())
    }

    /// The worktrees of the repository `id`, whether a space works in each
    /// or only holds it.
    pub(crate) async fn repository_worktrees(&self, id: &RepositoryId) -> Result<Vec<Workspace>> {
        Ok((self.worktrees().await?.into_iter())
            .filter(|worktree| worktree.repository_id() == id)
            .collect())
    }
}

/// The URL of the origin of `source`, the repository `name`, which the
/// other machines of the hub clone it from.
async fn shared_url(source: &str, name: &str) -> Result<String> {
    (shoal_git::origins().source_url(source).await?).with_context(|| {
        format!(
            "{name} has no origin for other machines to clone it from; add one with git remote add origin <url>"
        )
    })
}

#[cfg(test)]
mod tests;

/// The registered repository `id`.
pub(crate) fn one(state: &State, id: &RepositoryId) -> Result<Repository> {
    store::repository(state, id).with_context(|| format!("repository {id} is not registered"))
}

/// The record of the registered repository `id`.
fn stored(state: &State, id: &RepositoryId) -> Result<StoredRepository> {
    (state.get::<RepositoryKind>(&Key::new(id.as_str())).cloned())
        .with_context(|| format!("repository {id} is not registered"))
}

/// Record the newly registered `repository`.
pub(crate) fn register(tx: &Write<'_>, repository: &Repository) {
    tx.put(
        &RegisteredRepositoryWriter::new(),
        StoredRepository::registered(repository),
    );
}

/// Record the registered `repository` as it now stands, under its ID.
pub(crate) fn write(tx: &Write<'_>, repository: &Repository) -> Result<()> {
    let stored = stored(&tx.state(), &repository.id)?;
    tx.put(
        &RegisteredRepositoryWriter::new(),
        stored.updated(repository),
    );
    Ok(())
}

/// Record that the repository `id` stands at `state`, as a move or a
/// removal begins or ends.
pub(crate) fn stand(tx: &Write<'_>, id: &RepositoryId, state: RepositoryState) -> Result<()> {
    let stored = stored(&tx.state(), id)?;
    tx.put(&RegisteredRepositoryWriter::new(), stored.standing(state));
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
