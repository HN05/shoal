//! The registered repository a worktree outside Shoal belongs to, which
//! adopting it records it in.
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use shoal_core::{git, repository};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::{Repository, WorktreeRepository};

/// The repository of `repositories`, those the caller sees, whose checkout
/// owns the worktree at `path`; else the only one sharing its origin;
/// else those its caller picks among.
pub async fn worktree_repository(
    path: &Path,
    repositories: Vec<Repository>,
) -> Result<WorktreeRepository> {
    let common = git::common_dir(path)
        .await
        .with_context(|| format!("{} is not a Git worktree", path.display()))?;
    let mut checkouts = Vec::new();
    for repository in &repositories {
        // Checkouts may keep their Git directory elsewhere; an unreadable
        // one owns nothing.
        checkouts.push(git::common_dir(&repository.path).await.ok());
    }
    if let Some(owner) = owner(&common, &repositories, &checkouts) {
        return Ok(WorktreeRepository::Owner(owner));
    }
    let remote = repository::identity(&path.to_string_lossy()).await?;
    let mut origins = Vec::new();
    if remote.is_some() {
        for repository in &repositories {
            // An unreadable registration cannot share the remote.
            origins.push(
                repository::identity(&repository.source)
                    .await
                    .ok()
                    .flatten(),
            );
        }
    }
    Ok(sharing_origin(remote.as_deref(), repositories, &origins))
}

/// The repository whose checkout's Git directory, in `checkouts` beside
/// `repositories`, is the worktree's `common` one.
fn owner(
    common: &Path,
    repositories: &[Repository],
    checkouts: &[Option<PathBuf>],
) -> Option<RepositoryId> {
    (repositories.iter().zip(checkouts))
        .find(|(_, checkout)| checkout.as_deref() == Some(common))
        .map(|(repository, _)| repository.id.clone())
}

/// The only repository whose origin, in `origins` beside `repositories`,
/// is the worktree's `remote`; else those that share it, or every one
/// when none does.
fn sharing_origin(
    remote: Option<&str>,
    repositories: Vec<Repository>,
    origins: &[Option<String>],
) -> WorktreeRepository {
    let Some(remote) = remote else {
        return WorktreeRepository::Candidates(repositories);
    };
    let sharing: Vec<Repository> = (repositories.iter().zip(origins))
        .filter(|(_, origin)| origin.as_deref() == Some(remote))
        .map(|(repository, _)| repository.clone())
        .collect();
    match sharing.as_slice() {
        [only] => WorktreeRepository::Owner(only.id.clone()),
        [] => WorktreeRepository::Candidates(repositories),
        _ => WorktreeRepository::Candidates(sharing),
    }
}

#[cfg(test)]
mod tests;
