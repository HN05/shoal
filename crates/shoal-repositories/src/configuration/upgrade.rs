use std::path::Path;

use anyhow::{Context, Result};
use shoal_core::{config::repo, config_file::copies, fsutil::off_runtime};
use shoal_daemon_base::log;
use shoal_protocol::model::Repository;
use shoal_store::repositories::RepositoryKind;

use crate::{Repositories, records};

impl Repositories {
    pub async fn split_shared_settings(&self) {
        let pending: Vec<_> = self
            .store
            .state()
            .all::<RepositoryKind>()
            .filter(|stored| stored.needs_config_split())
            .map(Repository::from)
            .collect();
        for repository in pending {
            let id = repository.id.clone();
            if let Err(error) = self.split_settings(repository).await {
                log!("could not separate settings for repository {id}: {error:#}");
            }
        }
    }

    async fn split_settings(&self, repository: Repository) -> Result<()> {
        let id = repository.id.clone();
        if let Some(directory) = self.local_config_directory(repository).await? {
            off_runtime::run(move || move_settings(&directory)).await?;
        }
        self.store
            .write(move |tx| records::settings_split(tx, &id))
            .await
    }
}

fn move_settings(directory: &Path) -> Result<()> {
    let previous = repo::local_config_path(directory);
    if !previous.try_exists()? {
        return Ok(());
    }
    let shared = repo::shared_config_path(directory);
    let _local = copies::hold(&previous)?;
    let _shared = copies::hold(&shared)?;
    if previous.try_exists()? && !shared.try_exists()? {
        std::fs::rename(&previous, &shared)
            .with_context(|| format!("move {} to {}", previous.display(), shared.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
