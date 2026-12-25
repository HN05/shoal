use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};

use anyhow::Result;
use futures_util::{FutureExt as _, future::BoxFuture};
use shoal_daemon_base::notifications::About;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        PublicKey,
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
        items::{Taking, stale, taking},
    },
};

pub(crate) struct SharedRepositoryConfigs;

#[derive(Default)]
pub(crate) struct RepositoryConfigs {
    sharing: Sharing,
    joining: std::sync::Mutex<BTreeSet<OriginKey>>,
}

impl Kind for SharedRepositoryConfigs {
    type Key = OriginKey;
    type Value = String;

    const NAME: &'static str = "repository config";
    const STORED_NAME: &'static str = "local config";

    fn stored(value: &String) -> SharedValue {
        SharedValue::Text(value.clone())
    }

    fn from_stored(stored: SharedValue) -> anyhow::Result<String> {
        match stored {
            SharedValue::Text(text) => Ok(text),
            SharedValue::Repository { .. } => {
                anyhow::bail!("a shared {} holds a repository", Self::NAME)
            }
        }
    }

    fn sharing(hub: &Hub) -> &Sharing {
        &hub.shared_repository_configs.sharing
    }

    fn stored_key(text: &str) -> Result<OriginKey> {
        Ok(OriginKey::stored(text))
    }

    fn edits(edits: Vec<Edit<Self>>) -> Edits {
        Edits::RepositoryConfigs(edits)
    }

    fn copies(copies: Vec<Copy<Self>>) -> Copies {
        Copies::RepositoryConfigs(copies)
    }

    fn of(copies: Copies) -> Option<Vec<Copy<Self>>> {
        match copies {
            Copies::RepositoryConfigs(copies) => Some(copies),
            Copies::Files(_) | Copies::Repositories(_) => None,
        }
    }

    fn items<'a>(
        hub: &'a Hub,
        daemon: &'a dyn Daemon,
        agreed: &'a Agreed<Self>,
    ) -> BoxFuture<'a, Result<Items<Self>>> {
        let joining = hub
            .shared_repository_configs
            .joining
            .lock()
            .unwrap()
            .clone();
        async move { repository_configs(daemon, agreed, &joining).await }.boxed()
    }

    fn sendable<'a>(
        _: &'a Hub,
        _: &'a dyn Daemon,
        edits: Vec<Edit<Self>>,
    ) -> BoxFuture<'a, Vec<Edit<Self>>> {
        futures_util::future::ready(edits).boxed()
    }

    fn take<'a>(
        hub: &'a Arc<Hub>,
        daemon: &'a Arc<dyn Daemon>,
        _: &'a PublicKey,
        copies: Vec<Copy<Self>>,
        agreed: &'a Agreed<Self>,
        sent: &'a [Edit<Self>],
    ) -> BoxFuture<'a, Result<Vec<Copy<Self>>>> {
        hub.take_repository_config_copies(&**daemon, copies, agreed, sent)
            .boxed()
    }

    fn read_copies(hub: &Hub) {
        hub.shared_repository_configs.copies_read();
    }
}

impl RepositoryConfigs {
    fn wait_for_copies(&self, origin: &OriginKey) {
        self.joining.lock().unwrap().insert(origin.clone());
        self.sharing.reread();
    }

    fn copies_read(&self) {
        if !std::mem::take(&mut *self.joining.lock().unwrap()).is_empty() {
            self.sharing.changed();
        }
    }
}

fn shared_registrations(repositories: Vec<Repository>) -> BTreeMap<OriginKey, Vec<Repository>> {
    let mut shared = BTreeMap::<OriginKey, Vec<Repository>>::new();
    for repository in repositories {
        let url = (repository.shared_url.clone()).or_else(|| repository.origin.clone());
        if let Some(url) = url {
            shared
                .entry(OriginKey::of(&url))
                .or_default()
                .push(repository);
        }
    }
    shared
}

/// An origin no longer shared gives the copy it `agreed` on, since its file
/// is no edit. The origins `joining` wait for the hub's copies, so their
/// files are no edit yet.
async fn repository_configs(
    daemon: &dyn Daemon,
    agreed: &Agreed<SharedRepositoryConfigs>,
    joining: &BTreeSet<OriginKey>,
) -> Result<Items<SharedRepositoryConfigs>> {
    let mut shared = shared_registrations(daemon.registrations().repositories().await?);
    shared.retain(|origin, _| !joining.contains(origin));
    let agreed_value = |origin: &OriginKey| agreed.get(origin).and_then(|copy| copy.value.clone());
    let mut items: Items<SharedRepositoryConfigs> = (agreed.keys())
        .filter(|origin| !shared.contains_key(*origin))
        .filter_map(|origin| Some((origin.clone(), agreed_value(origin)?)))
        .collect();
    for (origin, registrations) in shared {
        let text = match daemon
            .registrations()
            .shared_repository_config_text(&registrations[0].id)
            .await
        {
            Ok(None) if agreed_value(&origin).is_some() => {
                let copy = &agreed[&origin];
                take_repository_config(daemon, &registrations[0].id, copy, None, None).await?;
                copy.value.clone()
            }
            Ok(text) => text,
            Err(error) => {
                log!("hub: could not read a shared repository config: {error:#}");
                agreed_value(&origin)
            }
        };
        if let Some(text) = text {
            items.insert(origin, text);
        }
    }
    Ok(items)
}

impl Hub {
    pub fn shared_repository_configs_changed(&self) {
        self.shared_repository_configs.sharing.changed();
    }

    pub async fn shared_registration_joined(
        &self,
        daemon: &dyn Daemon,
        id: &RepositoryId,
        origin: &OriginKey,
    ) {
        if let Err(error) = self.take_agreed_repository_config(daemon, id, origin).await {
            log!("hub: could not give a shared repository the hub's shared config: {error:#}");
        }
    }

    async fn take_agreed_repository_config(
        &self,
        daemon: &dyn Daemon,
        id: &RepositoryId,
        origin: &OriginKey,
    ) -> Result<()> {
        let Some(key) = self.sharing_hub_key(daemon).await? else {
            return Ok(());
        };
        let _round = self.hold_rounds::<SharedRepositoryConfigs>().await?;
        let agreed = self.agreed_copies::<SharedRepositoryConfigs>(&key).await?;
        let Some(copy) = agreed.get(origin) else {
            self.shared_repository_configs.wait_for_copies(origin);
            return Ok(());
        };
        if let Some(kept) = take_repository_config(daemon, id, copy, None, None).await? {
            self.tell_repository_configs_kept(daemon, &[kept]).await;
        }
        Ok(())
    }

    /// A copy a registration could not take is not agreed on,
    /// so the next round reads it again.
    async fn take_repository_config_copies(
        &self,
        daemon: &dyn Daemon,
        copies: Vec<Copy<SharedRepositoryConfigs>>,
        agreed: &Agreed<SharedRepositoryConfigs>,
        sent: &[Edit<SharedRepositoryConfigs>],
    ) -> Result<Vec<Copy<SharedRepositoryConfigs>>> {
        let shared = shared_registrations(daemon.registrations().repositories().await?);
        let (mut taken, mut kept) = (Vec::new(), Vec::new());
        for copy in copies {
            let agreed = agreed.get(&copy.key);
            if stale::<SharedRepositoryConfigs>(&copy, agreed) {
                continue;
            }
            let sent = sent.iter().find(|sent| sent.key == copy.key);
            let registrations = shared.get(&copy.key).map(Vec::as_slice);
            let written = take_into(
                daemon,
                registrations.unwrap_or_default(),
                &copy,
                agreed,
                sent,
            );
            let written = written.await;
            kept.extend(written.kept);
            match written.all {
                true => taken.push(copy),
                false => self.shared_repository_configs.sharing.missed(),
            }
        }
        if !kept.is_empty() {
            self.tell_repository_configs_kept(daemon, &kept).await;
        }
        Ok(taken)
    }

    async fn tell_repository_configs_kept(&self, daemon: &dyn Daemon, kept: &[PathBuf]) {
        let kept: Vec<String> = (kept.iter())
            .map(|path| path.display().to_string())
            .collect();
        let message = format!(
            "The hub's copy of a shared repository config replaced edits this machine had not sent it; they stay in {}",
            kept.join(", ")
        );
        (self.notify(
            daemon,
            About::named(None),
            AlertKind::SharedFileKept,
            message,
        ))
        .await;
    }
}

struct Written {
    kept: Vec<PathBuf>,
    all: bool,
}

async fn take_into(
    daemon: &dyn Daemon,
    registrations: &[Repository],
    copy: &Copy<SharedRepositoryConfigs>,
    agreed: Option<&Copy<SharedRepositoryConfigs>>,
    sent: Option<&Edit<SharedRepositoryConfigs>>,
) -> Written {
    let mut written = Written {
        kept: Vec::new(),
        all: true,
    };
    for repository in registrations {
        let id = &repository.id;
        match take_repository_config(daemon, id, copy, agreed, sent).await {
            Ok(kept) => written.kept.extend(kept),
            Err(error) => {
                log!(
                    "hub: could not give {} the hub's copy of its shared config: {error:#}",
                    repository.display_name()
                );
                written.all = false;
            }
        }
    }
    written
}

async fn take_repository_config(
    daemon: &dyn Daemon,
    id: &RepositoryId,
    copy: &Copy<SharedRepositoryConfigs>,
    agreed: Option<&Copy<SharedRepositoryConfigs>>,
    sent: Option<&Edit<SharedRepositoryConfigs>>,
) -> Result<Option<PathBuf>> {
    let file = daemon
        .registrations()
        .shared_repository_config_text(id)
        .await?;
    match taking::<SharedRepositoryConfigs>(copy, file.as_ref(), agreed, sent) {
        Taking::Stale | Taking::Agree => Ok(None),
        Taking::Write { keep } => {
            let text = copy.value.clone();
            daemon
                .registrations()
                .take_repository_config_copy(id, file, text, keep)
                .await
        }
    }
}

#[cfg(test)]
mod tests;
