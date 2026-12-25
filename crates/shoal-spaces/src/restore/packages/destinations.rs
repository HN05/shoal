use crate::Spaces;
use crate::daemon::Daemon;
use crate::scope::Requester;
use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result};

use crate::scope::Caller;
use crate::{model::RemovedSpace, repository::NotRegistered, transfer::Manifest};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::repository::Selector;

#[derive(Default)]
pub(super) struct Destinations {
    own: Option<RepositoryId>,
    here: BTreeMap<RepositoryId, RepositoryId>,
}

impl Destinations {
    pub(super) fn own(&self) -> Option<&RepositoryId> {
        self.own.as_ref()
    }

    pub(super) fn of(&self, space: &RemovedSpace) -> Option<Selector> {
        let there = space.repository_id.as_ref()?;
        self.here.get(there).map(|here| here.clone().into())
    }
}

impl Spaces {
    /// A scoped `caller` imports every space only into its own repository and
    /// clones none.
    pub(super) async fn destinations(
        &self,
        daemon: &dyn Daemon,
        manifest: &Manifest,
        repository: Option<&Selector>,
        caller: &Caller,
    ) -> Result<Destinations> {
        let mut destinations = Destinations::default();
        if let Some(there) = &manifest.space.record.repository_id {
            let here = match repository {
                Some(named) => {
                    daemon
                        .repositories()
                        .repository(crate::repository::Selector::from(named))
                        .await?
                        .id
                }
                None => self.own_destination(daemon, manifest, caller).await?,
            };
            destinations.own = Some(here.clone());
            destinations.here.insert(there.clone(), here);
        }
        for carried in &manifest.carried {
            let Some(there) = &carried.space.record.repository_id else {
                continue;
            };
            if destinations.here.contains_key(there) {
                continue;
            }
            let name = &carried.space.record.name;
            let here = async {
                let origin =
                    (carried.remote_url.clone()).context("its repository has no origin")?;
                self.with_origin(daemon, origin, caller).await
            };
            let here = (here.await).with_context(|| format!("{name} goes with it, but"))?;
            destinations.here.insert(there.clone(), here);
        }
        Ok(destinations)
    }

    async fn own_destination(
        &self,
        daemon: &dyn Daemon,
        manifest: &Manifest,
        caller: &Caller,
    ) -> Result<RepositoryId> {
        let origin = (manifest.remote_url.clone()).context(
            "the exported repository has no origin; select the repository to import into with --repo",
        )?;
        self.with_origin(daemon, origin, caller).await
    }

    async fn with_origin(
        &self,
        daemon: &dyn Daemon,
        origin: String,
        caller: &Caller,
    ) -> Result<RepositoryId> {
        if let Some(id) = self.registered_destination(daemon, &origin, caller).await? {
            return Ok(id);
        }
        let source = clone_source(origin).into();
        let cloned = daemon
            .repositories()
            .register_repository(source, None, None)
            .await?;
        Ok(cloned.id)
    }

    pub(in crate::restore) async fn registered_destination(
        &self,
        daemon: &dyn Daemon,
        origin: &str,
        caller: &Caller,
    ) -> Result<Option<RepositoryId>> {
        let repositories = daemon.repositories().all().await?;
        let key = crate::repository::OriginKey::of(origin);
        let selector = match crate::repository::with_origin(&repositories, &key) {
            Some(recorded) => crate::repository::Selector::from(&recorded.id),
            None => crate::repository::named(origin.to_owned())?,
        };
        if !caller.clones_repositories() {
            const REFUSAL: &str = "scoped processes import only into their own repository";
            let own = daemon
                .coordination()
                .own_repository(daemon.coordination_daemon(), caller, &selector, REFUSAL)
                .await?;
            return Ok(Some(
                daemon
                    .repositories()
                    .repository(crate::repository::Selector::from(&own))
                    .await?
                    .id,
            ));
        }
        match daemon.repositories().repository(selector).await {
            Ok(repository) => Ok(Some(repository.id)),
            Err(error) if NotRegistered::refused(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// A local path goes as its `file:` URL, since registering a path takes it as a
/// checkout in place.
fn clone_source(origin: String) -> String {
    match Path::new(&origin).is_absolute() {
        true => format!("file://{origin}"),
        false => origin,
    }
}
