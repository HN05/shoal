//! Git data
//! never goes through the hub: machines clone from the origin.
use std::{collections::HashMap, sync::Arc};

use anyhow::Result;
use futures_util::{FutureExt as _, future::BoxFuture};
use shoal_daemon_base::notifications::About;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        PublicKey,
        shared_repositories::SharedRepository,
        sharing::{Copies, Edits},
    },
    model::Repository,
    repository::OriginKey,
};

use super::values::SharedValue;
use crate::{
    Hub,
    daemon::Daemon,
    log,
    sharing::{
        Agreed, Copy, Edit, Items, Kind, Sharing,
        items::{Taking, taking},
    },
};

pub(crate) struct SharedRepositories;

#[derive(Default)]
pub(crate) struct Repositories {
    sharing: Sharing,
    cloning: Cloning,
}

impl Kind for SharedRepositories {
    type Key = OriginKey;
    type Value = SharedRepository;

    const NAME: &'static str = "repository";

    fn stored(value: &SharedRepository) -> SharedValue {
        let SharedRepository { url, name } = value.clone();
        SharedValue::Repository { url, name }
    }

    fn from_stored(stored: SharedValue) -> Result<SharedRepository> {
        match stored {
            SharedValue::Repository { url, name } => Ok(SharedRepository { url, name }),
            SharedValue::Text(_) => anyhow::bail!("a shared repository holds text"),
        }
    }

    fn sharing(hub: &Hub) -> &Sharing {
        &hub.shared_repositories.sharing
    }

    fn stored_key(text: &str) -> Result<OriginKey> {
        Ok(OriginKey::stored(text))
    }

    fn edits(edits: Vec<Edit<Self>>) -> Edits {
        Edits::Repositories(edits)
    }

    fn copies(copies: Vec<Copy<Self>>) -> Copies {
        Copies::Repositories(copies)
    }

    fn of(copies: Copies) -> Option<Vec<Copy<Self>>> {
        match copies {
            Copies::Repositories(copies) => Some(copies),
            Copies::Files(_) | Copies::RepositoryConfigs(_) => None,
        }
    }

    fn items<'a>(
        _: &'a Hub,
        daemon: &'a dyn Daemon,
        agreed: &'a Agreed<Self>,
    ) -> BoxFuture<'a, Result<Items<Self>>> {
        async move {
            Ok(shared(
                &daemon.registrations().repositories().await?,
                agreed,
            ))
        }
        .boxed()
    }

    fn sendable<'a>(
        _: &'a Hub,
        _: &'a dyn Daemon,
        edits: Vec<Edit<Self>>,
    ) -> BoxFuture<'a, Vec<Edit<Self>>> {
        std::future::ready(edits).boxed()
    }

    fn take<'a>(
        hub: &'a Arc<Hub>,
        daemon: &'a Arc<dyn Daemon>,
        key: &'a PublicKey,
        copies: Vec<Copy<Self>>,
        agreed: &'a Agreed<Self>,
        sent: &'a [Edit<Self>],
    ) -> BoxFuture<'a, Result<Vec<Copy<Self>>>> {
        hub.take_repository_copies(daemon, key, copies, agreed, sent)
            .boxed()
    }
}

/// Each shared item is keyed by its origin, as the copy agreed on with the hub
/// has it, so a name or URL of its own here is no edit.
pub(crate) fn shared(
    repositories: &[Repository],
    agreed: &Agreed<SharedRepositories>,
) -> Items<SharedRepositories> {
    (repositories.iter())
        .filter_map(|repository| {
            let url = repository.shared_url.as_ref()?;
            let origin = OriginKey::of(url);
            let agreed = agreed.get(&origin).and_then(|copy| copy.value.clone());
            let value = agreed.unwrap_or_else(|| SharedRepository {
                url: url.clone(),
                name: repository.display_name().to_owned(),
            });
            Some((origin, value))
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Applying {
    Share(Vec<RepositoryId>, Option<String>),
    Join(RepositoryId, String),
    Clone,
}

pub(crate) async fn applying(
    copy: &Copy<SharedRepositories>,
    repositories: &[Repository],
) -> Applying {
    let of_origin = |repository: &&Repository| {
        (repository.shared_url.as_deref()).is_some_and(|url| OriginKey::of(url) == copy.key)
    };
    let shared: Vec<RepositoryId> = (repositories.iter())
        .filter(of_origin)
        .map(|repository| repository.id.clone())
        .collect();
    let Some(value) = &copy.value else {
        return Applying::Share(shared, None);
    };
    if !shared.is_empty() {
        return Applying::Share(shared, Some(value.url.clone()));
    }
    match shoal_core::repository::with_origin(repositories, &copy.key) {
        Some(registered) => Applying::Join(registered.id.clone(), value.url.clone()),
        None => Applying::Clone,
    }
}

impl Hub {
    pub fn shared_repositories_changed(&self) {
        self.shared_repositories.sharing.changed();
    }

    async fn take_repository_copies(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        key: &PublicKey,
        copies: Vec<Copy<SharedRepositories>>,
        agreed: &Agreed<SharedRepositories>,
        sent: &[Edit<SharedRepositories>],
    ) -> Result<Vec<Copy<SharedRepositories>>> {
        let repositories = daemon.registrations().repositories().await?;
        let items = shared(&repositories, agreed);
        let mut taken = Vec::new();
        for copy in copies {
            let sent = sent.iter().find(|sent| sent.key == copy.key);
            let item = (items.get(&copy.key), agreed.get(&copy.key));
            match taking::<SharedRepositories>(&copy, item.0, item.1, sent) {
                Taking::Stale => continue,
                Taking::Agree => {}
                Taking::Write { .. } => {
                    let applied = applying(&copy, &repositories).await;
                    if !self.apply(daemon, key, applied, &copy).await? {
                        continue;
                    }
                }
            }
            taken.push(copy);
        }
        Ok(taken)
    }

    async fn apply(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        key: &PublicKey,
        applied: Applying,
        copy: &Copy<SharedRepositories>,
    ) -> Result<bool> {
        match applied {
            Applying::Share(ids, url) => {
                for id in &ids {
                    daemon
                        .registrations()
                        .share_repository_as(id, url.clone())
                        .await?;
                }
                Ok(true)
            }
            Applying::Join(id, url) => {
                daemon
                    .registrations()
                    .share_repository_as(&id, Some(url))
                    .await?;
                (self.shared_registration_joined(&**daemon, &id, &copy.key)).await;
                Ok(true)
            }
            Applying::Clone => {
                self.clone_shared(daemon, key, copy.clone());
                Ok(false)
            }
        }
    }

    fn clone_shared(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        key: &PublicKey,
        copy: Copy<SharedRepositories>,
    ) {
        let origin = copy.key.clone();
        if !self.shared_repositories.cloning.start(copy) {
            return;
        }
        let (hub, daemon, key) = (self.clone(), daemon.clone(), key.clone());
        tokio::spawn(async move {
            let Some(_operation) = hub.gates.operation_unless_exiting().await else {
                hub.shared_repositories.cloning.end(&origin);
                return;
            };
            hub.register_shared(&daemon, &key, origin).await;
        });
    }

    async fn register_shared(&self, daemon: &Arc<dyn Daemon>, key: &PublicKey, origin: OriginKey) {
        let cloning = &self.shared_repositories.cloning;
        let Some(SharedRepository { url, name }) = cloning.newest(&origin) else {
            cloning.end(&origin);
            return;
        };
        let cloned = daemon
            .registrations()
            .register_clone(url.clone(), name.clone())
            .await;
        let round = self.hold_rounds::<SharedRepositories>().await;
        let copy = cloning.end(&origin);
        let shared = match (round, cloned, copy) {
            (Ok(_round), Ok(repository), Some(copy)) => {
                self.share_clone(daemon, key, &repository, copy).await
            }
            (Ok(_), Ok(_), None) => Ok(()),
            (Err(error), ..) | (_, Err(error), _) => Err(error),
        };
        if let Err(error) = shared {
            self.tell_clone_failed(&**daemon, &name, &url, error).await;
        }
    }

    /// Agrees on the copy unless the machine agreed on a later copy meanwhile, such
    /// as one that unshares it.
    async fn share_clone(
        &self,
        daemon: &Arc<dyn Daemon>,
        key: &PublicKey,
        repository: &Repository,
        copy: Copy<SharedRepositories>,
    ) -> Result<()> {
        let agreed = self.agreed_copies::<SharedRepositories>(key).await?;
        if (agreed.get(&copy.key)).is_some_and(|agreed| agreed.revision >= copy.revision) {
            return Ok(());
        }
        let url = copy.value.as_ref().map(|value| value.url.clone());
        let joined = url.is_some();
        daemon
            .registrations()
            .share_repository_as(&repository.id, url)
            .await?;
        if joined {
            (self.shared_registration_joined(&**daemon, &repository.id, &copy.key)).await;
        }
        self.agree::<SharedRepositories>(key, vec![copy]).await
    }

    async fn tell_clone_failed(
        &self,
        daemon: &dyn Daemon,
        name: &str,
        url: &str,
        error: anyhow::Error,
    ) {
        let message = format!(
            "Could not register {name}, which another machine of the hub shares, as a clone of {url}: {error:#}; fix that, then run shoal repo add {url} --shared, or Shoal tries again when this machine next connects to the hub, which for the hub's own machine is when its daemon restarts"
        );
        log!("hub: {message}");
        (self.notify(
            daemon,
            About::named(None),
            AlertKind::SharedRepositoryFailed,
            message,
        ))
        .await;
    }
}

#[derive(Default)]
struct Cloning(std::sync::Mutex<HashMap<OriginKey, Copy<SharedRepositories>>>);

impl Cloning {
    fn start(&self, copy: Copy<SharedRepositories>) -> bool {
        let mut cloning = self.0.lock().unwrap();
        cloning.insert(copy.key.clone(), copy).is_none()
    }

    fn newest(&self, origin: &OriginKey) -> Option<SharedRepository> {
        let cloning = self.0.lock().unwrap();
        cloning.get(origin).and_then(|copy| copy.value.clone())
    }

    fn end(&self, origin: &OriginKey) -> Option<Copy<SharedRepositories>> {
        self.0.lock().unwrap().remove(origin)
    }
}

#[cfg(test)]
mod tests;
