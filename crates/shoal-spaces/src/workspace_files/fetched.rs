use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result};
use shoal_protocol::{
    files::FetchedDirectory,
    model::{Located, Repository},
    repository::Selector,
};

use crate::{
    repository::NotRegistered,
    scope::Caller,
    shoal_dirs::{Contents, ShoalDir},
};
use shoal_protocol::space_names::SpaceSelector;

impl Spaces {
    pub async fn fetched_directory(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
    ) -> Result<FetchedDirectory> {
        let located = self.locate_space(daemon, caller, selector).await?;
        let home = self.fetched_home(daemon, &located).await?;
        let path = home.root().join(located.id().as_str());
        let created = path.clone();
        tokio::task::spawn_blocking(move || {
            home.create()?;
            std::fs::create_dir_all(&created)
                .with_context(|| format!("create {}", created.display()))
        })
        .await??;
        Ok(FetchedDirectory { path })
    }

    async fn fetched_home(&self, daemon: &dyn Daemon, located: &Located) -> Result<ShoalDir> {
        match registered_for(daemon, located).await? {
            Some(repository) => Ok(ShoalDir::of(&repository, Contents::Fetched)),
            None => self.fetched_outside_repositories(),
        }
    }

    fn fetched_outside_repositories(&self) -> Result<ShoalDir> {
        let root_dir = self.config.current().root_dir(&self.paths)?;
        let owner = self.root_dir_owner();
        Ok(ShoalDir::outside_repositories(
            &root_dir,
            &owner,
            Contents::Fetched,
        ))
    }
}

/// This machine's registration of the repository of the space `located`
/// names: its own, or for another machine's space the one whose recorded
/// origin has the key that machine lists.
async fn registered_for(daemon: &dyn Daemon, located: &Located) -> Result<Option<Repository>> {
    match located {
        Located::Here(space) => {
            let Some(id) = space.repository_id() else {
                return Ok(None);
            };
            match daemon.repositories().repository(Selector::from(id)).await {
                Ok(repository) => Ok(Some(repository)),
                Err(error) if NotRegistered::refused(&error) => Ok(None),
                Err(error) => Err(error),
            }
        }
        Located::Elsewhere { space, .. } => {
            let listed = space.space.repository.as_ref();
            let Some(origin) = listed.and_then(|repository| repository.origin.as_deref()) else {
                return Ok(None);
            };
            let repositories = daemon.repositories().all().await?;
            Ok(crate::repository::with_origin(&repositories, origin).cloned())
        }
    }
}

pub mod copies;
pub mod expiry;

#[cfg(test)]
mod tests;
