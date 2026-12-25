use shoal_daemon_base::claims::{Claim, ClaimKind};
use std::{
    collections::BTreeMap,
    convert::Infallible,
    fmt,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use anyhow::{Result, anyhow, bail};
use futures_util::future::BoxFuture;
use serde::{Serialize, de::DeserializeOwned};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{
    PublicKey,
    link::{Call, Reply},
    sharing::{self, Copies, Edits},
};

use crate::{Hub, daemon::Daemon, log, membership, session::Calls};
use config::SharedFiles;
use repositories::SharedRepositories;
use repository_configs::SharedRepositoryConfigs;

pub(crate) mod agreed;
pub(crate) mod config;
pub(crate) mod copies;
pub(crate) mod items;
pub(crate) mod repositories;
pub(crate) mod repository_configs;
mod values;

const LOOK_EVERY: Duration = Duration::from_secs(10);

pub(crate) trait Kind: Sized + Send + Sync + 'static {
    type Key: Clone + Ord + fmt::Debug + fmt::Display + Send + Sync;
    type Value: Clone + PartialEq + fmt::Debug + Serialize + DeserializeOwned + Send + Sync;

    const NAME: &'static str;
    const STORED_NAME: &'static str = Self::NAME;

    fn sharing(hub: &Hub) -> &Sharing;

    /// The key a stored copy names.
    fn stored_key(text: &str) -> Result<Self::Key>;

    fn edits(edits: Vec<Edit<Self>>) -> Edits;

    fn copies(copies: Vec<Copy<Self>>) -> Copies;

    fn of(copies: Copies) -> Option<Vec<Copy<Self>>>;

    fn items<'a>(
        hub: &'a Hub,
        daemon: &'a dyn Daemon,
        agreed: &'a Agreed<Self>,
    ) -> BoxFuture<'a, Result<Items<Self>>>;

    fn sendable<'a>(
        hub: &'a Hub,
        daemon: &'a dyn Daemon,
        edits: Vec<Edit<Self>>,
    ) -> BoxFuture<'a, Vec<Edit<Self>>>;

    fn take<'a>(
        hub: &'a Arc<Hub>,
        daemon: &'a Arc<dyn Daemon>,
        key: &'a PublicKey,
        copies: Vec<Copy<Self>>,
        agreed: &'a Agreed<Self>,
        sent: &'a [Edit<Self>],
    ) -> BoxFuture<'a, Result<Vec<Copy<Self>>>>;

    fn read_copies(_: &Hub) {}

    fn stored(value: &Self::Value) -> values::SharedValue;

    fn from_stored(stored: values::SharedValue) -> Result<Self::Value>;
}

pub(crate) type Edit<S> = sharing::Edit<<S as Kind>::Key, <S as Kind>::Value>;

pub(crate) type Copy<S> = sharing::Copy<<S as Kind>::Key, <S as Kind>::Value>;

pub(crate) type Items<S> = BTreeMap<<S as Kind>::Key, <S as Kind>::Value>;

pub(crate) type Agreed<S> = BTreeMap<<S as Kind>::Key, Copy<S>>;

#[derive(Default)]
pub(crate) struct Sharing {
    missed: std::sync::atomic::AtomicBool,
    changed: tokio::sync::Notify,
}

impl Sharing {
    pub(crate) fn changed(&self) {
        self.changed.notify_one();
    }

    pub(crate) fn missed(&self) {
        self.missed.store(true, Ordering::SeqCst);
    }

    pub(crate) fn reread(&self) {
        self.missed();
        self.changed();
    }
}

pub(crate) enum To<'a> {
    Link(&'a Calls),
    Own(MemberId),
}

impl To<'_> {
    fn own(&self) -> bool {
        matches!(self, Self::Own(_))
    }
}

impl Hub {
    pub(super) async fn keep_sharing(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        calls: &Calls,
    ) -> Infallible {
        self.keep_sharing_all(daemon, &To::Link(calls)).await
    }

    pub(super) async fn keep_sharing_own(self: &Arc<Self>, daemon: &Arc<dyn Daemon>) {
        let mut reloaded = self.config.watch();
        loop {
            if self.is_hub(&**daemon) {
                match self.own_member().await {
                    Ok(own) => {
                        let own = To::Own(own);
                        tokio::select! {
                            never = self.keep_sharing_all(daemon, &own) => match never {},
                            () = self.hub_role_ended(&**daemon) => {}
                        }
                    }
                    Err(error) => {
                        log!("hub: could not share with the hub: {error:#}");
                        tokio::time::sleep(LOOK_EVERY).await;
                    }
                }
            } else if reloaded.changed().await.is_err() {
                return;
            }
            reloaded.borrow_and_update();
        }
    }

    pub(crate) async fn hub_role_ended(&self, daemon: &dyn Daemon) {
        let mut reloaded = self.config.watch();
        while self.is_hub(daemon) {
            if reloaded.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }

    async fn keep_sharing_all(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        hub: &To<'_>,
    ) -> Infallible {
        tokio::select! {
            never = self.keep_sharing_with::<SharedFiles>(daemon, hub) => never,
            never = self.keep_sharing_with::<SharedRepositories>(daemon, hub) => never,
            never = self.keep_sharing_with::<SharedRepositoryConfigs>(daemon, hub) => never,
        }
    }

    async fn keep_sharing_with<S: Kind>(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        hub: &To<'_>,
    ) -> Infallible {
        let mut reloaded = self.config.watch();
        let mut knows = false;
        loop {
            match self
                .slow_record
                .pass("hub sharing", self.share_round::<S>(daemon, hub, knows))
                .await
            {
                Ok(()) if !knows => {
                    knows = true;
                    continue;
                }
                Ok(()) => {}
                Err(error) => log!("hub: could not share the shared {}s: {error:#}", S::NAME),
            }
            tokio::select! {
                () = tokio::time::sleep(LOOK_EVERY) => {}
                () = S::sharing(self).changed.notified() => {}
                changed = reloaded.changed() => {
                    if changed.is_err() {
                        std::future::pending::<()>().await;
                    }
                }
            }
        }
    }

    /// A round claims
    /// its kind while the machine compares its items with the hub's copies
    /// and takes them, so a copy the hub sends waits for a round that sent
    /// an edit of its item.
    pub(crate) async fn hold_rounds<S: Kind>(&self) -> Result<Claim> {
        self.claim(ClaimKind::SharedRound, S::NAME).await
    }

    pub(crate) async fn share_round<S: Kind>(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        hub: &To<'_>,
        knows: bool,
    ) -> Result<()> {
        let sharing = S::sharing(self);
        let _round = self.hold_rounds::<S>().await?;
        let key = self.shared_hub_key(hub.own()).await?;
        let agreed = self.agreed_copies::<S>(&key).await?;
        let items = S::items(self, &**daemon, &agreed).await?;
        let edits = items::edits::<S>(&items, &agreed, knows);
        let edits = S::sendable(self, &**daemon, edits).await;
        // Taken, so a copy the kind does not take in this round's
        // exchange has the next round read the copies again.
        let missed = sharing.missed.swap(false, Ordering::SeqCst);
        if edits.is_empty() && knows && !missed {
            return Ok(());
        }
        let shared = self.exchange_copies::<S>(daemon, hub, &key, agreed, edits);
        let shared = shared.await;
        match &shared {
            Ok(()) => S::read_copies(self),
            Err(_) => sharing.missed(),
        }
        shared
    }

    async fn exchange_copies<S: Kind>(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        hub: &To<'_>,
        key: &PublicKey,
        agreed: Agreed<S>,
        edits: Vec<Edit<S>>,
    ) -> Result<()> {
        let copies = self.share_with::<S>(daemon, hub, edits.clone()).await?;
        // Held so the daemon never exits between taking a copy and
        // recording that it agrees on it, as answering the hub's calls is.
        let Some(_operation) = self.gates.operation_unless_exiting().await else {
            bail!("the daemon is exiting");
        };
        self.take_copies::<S>(daemon, key, copies, agreed, edits)
            .await
    }

    async fn share_with<S: Kind>(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        hub: &To<'_>,
        edits: Vec<Edit<S>>,
    ) -> Result<Vec<Copy<S>>> {
        match hub {
            To::Own(own) => self.take_shared_edits::<S>(daemon, own, edits).await,
            To::Link(calls) => {
                let edits = S::edits(edits);
                match calls.call(Call::Share { edits }).await? {
                    Reply::Shared(copies) => S::of(copies)
                        .ok_or_else(|| anyhow!("the hub answered with copies of another kind")),
                    reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
                }
            }
        }
    }

    /// Tells the copies agreed on with this hub from those of another.
    async fn shared_hub_key(&self, own: bool) -> Result<PublicKey> {
        if own {
            return Ok(self.hub_identity().await?.public.clone());
        }
        let joined = membership::load(&self.store.state());
        let joined = joined.ok_or_else(|| anyhow!("this machine joined no network"))?;
        Ok(joined.hub_key)
    }

    pub(crate) async fn sharing_hub_key(&self, daemon: &dyn Daemon) -> Result<Option<PublicKey>> {
        if self.is_hub(daemon) {
            return self.shared_hub_key(true).await.map(Some);
        }
        let joined = membership::load(&self.store.state());
        Ok(joined.map(|joined| joined.hub_key))
    }

    pub(super) async fn take_sent(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        own: bool,
        copies: Copies,
    ) -> Result<()> {
        match copies {
            Copies::Repositories(copies) => {
                (self.take_sent_copies::<SharedRepositories>(daemon, own, copies)).await
            }
            Copies::Files(copies) => {
                self.take_sent_copies::<SharedFiles>(daemon, own, copies)
                    .await
            }
            Copies::RepositoryConfigs(copies) => {
                (self.take_sent_copies::<SharedRepositoryConfigs>(daemon, own, copies)).await
            }
        }
    }

    pub(crate) async fn take_sent_copies<S: Kind>(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        own: bool,
        copies: Vec<Copy<S>>,
    ) -> Result<()> {
        let sharing = S::sharing(self);
        let taken = async {
            let _round = self.hold_rounds::<S>().await?;
            let key = self.shared_hub_key(own).await?;
            let agreed = self.agreed_copies::<S>(&key).await?;
            self.take_copies::<S>(daemon, &key, copies, agreed, Vec::new())
                .await
        };
        let taken = taken.await;
        if taken.is_err() {
            sharing.missed();
        }
        taken
    }

    async fn take_copies<S: Kind>(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        key: &PublicKey,
        copies: Vec<Copy<S>>,
        agreed: Agreed<S>,
        sent: Vec<Edit<S>>,
    ) -> Result<()> {
        let taken = S::take(self, daemon, key, copies, &agreed, &sent).await?;
        self.agree::<S>(key, taken).await
    }

    pub(crate) async fn agree<S: Kind>(&self, key: &PublicKey, copies: Vec<Copy<S>>) -> Result<()> {
        let key = key.clone();
        (self.store)
            .write(move |tx| {
                agreed::record::<S>(tx, &key, &copies);
                Ok(())
            })
            .await
    }

    pub(crate) async fn agreed_copies<S: Kind>(&self, key: &PublicKey) -> Result<Agreed<S>> {
        agreed::load::<S>(&self.store.state(), key)
    }

    pub(super) async fn take_edits(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        from: &MemberId,
        edits: Edits,
    ) -> Result<Copies> {
        Ok(match edits {
            Edits::Files(edits) => Copies::Files(
                self.take_shared_edits::<SharedFiles>(daemon, from, edits)
                    .await?,
            ),
            Edits::Repositories(edits) => Copies::Repositories(
                (self.take_shared_edits::<SharedRepositories>(daemon, from, edits)).await?,
            ),
            Edits::RepositoryConfigs(edits) => Copies::RepositoryConfigs(
                (self.take_shared_edits::<SharedRepositoryConfigs>(daemon, from, edits)).await?,
            ),
        })
    }

    pub(crate) async fn take_shared_edits<S: Kind>(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        from: &MemberId,
        edits: Vec<Edit<S>>,
    ) -> Result<Vec<Copy<S>>> {
        self.links.share_with(from, S::NAME);
        let (changed, copies) = (self.store)
            .write(move |tx| {
                Ok((
                    copies::record::<S>(tx, edits)?,
                    copies::list::<S>(&tx.state())?,
                ))
            })
            .await?;
        if !changed.is_empty() {
            self.send_copies::<S>(daemon, from, changed).await?;
        }
        Ok(copies)
    }

    async fn send_copies<S: Kind>(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        from: &MemberId,
        changed: Vec<Copy<S>>,
    ) -> Result<()> {
        let own = self.own_member().await?;
        for (member, calls) in self.links.sharing(S::NAME) {
            if &member == from {
                continue;
            }
            let copies = S::copies(changed.clone());
            tokio::spawn(async move {
                if let Err(error) = send(&calls, copies).await {
                    log!(
                        "hub: could not send a machine the shared {}s: {error:#}",
                        S::NAME
                    );
                }
            });
        }
        if from != &own {
            let (hub, daemon) = (self.clone(), daemon.clone());
            tokio::spawn(async move {
                let Some(_operation) = hub.gates.operation_unless_exiting().await else {
                    return;
                };
                if let Err(error) = hub.take_sent_copies::<S>(&daemon, true, changed).await {
                    log!(
                        "hub: could not take the shared {}s here: {error:#}",
                        S::NAME
                    );
                }
            });
        }
        Ok(())
    }
}

async fn send(calls: &Calls, copies: Copies) -> Result<()> {
    match calls.call(Call::Shared { copies }).await? {
        Reply::Delivered => Ok(()),
        reply => Err(anyhow!("the machine answered with an unexpected {reply:?}")),
    }
}
