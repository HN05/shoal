use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow, bail};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    directory::Directory,
    link::{Call, Reply},
    pool::{Offer, PoolChanged, PooledTask},
};
use tokio::sync::{Notify, watch};

use super::{claims, decide};
use crate::{
    Hub,
    daemon::Daemon,
    log,
    messages::{Messages, write_message},
    placement::placed_machines,
    reports::RETRY,
    session::Calls,
    streams::Outgoing,
};

#[derive(Default)]
pub(crate) struct Offered {
    offers: Mutex<Vec<Offer>>,
    pub(super) wake: Notify,
}

impl Offered {
    pub(super) fn task(&self, space: &SpaceId) -> Option<PooledTask> {
        let offers = self.offers.lock().unwrap();
        let offer = offers.iter().find(|offer| &offer.task.space == space)?;
        Some(offer.task.clone())
    }

    pub(super) fn drop_offer(&self, space: &SpaceId) {
        (self.offers.lock().unwrap()).retain(|offer| &offer.task.space != space);
    }
}

pub(crate) struct Changes(watch::Sender<u64>);

impl Default for Changes {
    fn default() -> Self {
        Self(watch::Sender::new(0))
    }
}

impl Changes {
    #[cfg(test)]
    pub(crate) fn watch(&self) -> watch::Receiver<u64> {
        self.0.subscribe()
    }
}

impl Hub {
    pub async fn pool_offers(&self) -> Result<Vec<Offer>> {
        let claimed = claims::all(&self.store.state());
        let claimed = |space: &SpaceId| claimed.iter().any(|claimed| &claimed.space == space);
        let offers = self.offered.offers.lock().unwrap().clone();
        let late = (self.late_wins.all().into_iter()).map(|task| Offer { task, scarcity: 1 });
        Ok((offers.into_iter())
            .filter(|offer| !claimed(&offer.task.space))
            .chain(late)
            .collect())
    }

    pub(super) async fn refresh_offers(&self, daemon: &dyn Daemon) -> Result<()> {
        let mut taken = Vec::new();
        for offer in self.read_offers(daemon).await? {
            if self.takes_offer(daemon, &offer).await? {
                taken.push(offer);
            }
        }
        self.keep_offers(daemon, taken);
        Ok(())
    }

    /// Judges only what the hub cannot. The hub judged the rest.
    async fn takes_offer(&self, daemon: &dyn Daemon, offer: &Offer) -> Result<bool> {
        let Some(job) = offer.task.job() else {
            return Ok(true);
        };
        match offer.task.request.origin.as_ref() {
            Some(origin) => daemon.pooled_jobs().runs_job(origin, job).await,
            None => Ok(false),
        }
    }

    pub(super) fn keep_offers(&self, daemon: &dyn Daemon, offers: Vec<Offer>) {
        let key = |offers: &[Offer]| -> Vec<_> {
            (offers.iter())
                .map(|offer| {
                    (
                        offer.task.space.clone(),
                        offer.task.priority,
                        offer.scarcity,
                    )
                })
                .collect()
        };
        let mut kept = self.offered.offers.lock().unwrap();
        let changed = key(kept.as_slice()) != key(&offers);
        *kept = offers;
        drop(kept);
        if changed {
            daemon.queue().wake_admission();
        }
    }

    async fn read_offers(&self, daemon: &dyn Daemon) -> Result<Vec<Offer>> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.offers_for(daemon, &own).await;
        }
        match self.through_hub(Call::Offers).await? {
            Reply::Offers(offers) => Ok(offers),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    pub(crate) async fn offers_for(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
    ) -> Result<Vec<Offer>> {
        let entries = self.local_pool_entries().await?;
        let members = self.local_hub_overview(daemon).await?.members;
        let connected = placed_machines(members.iter(), None);
        let own = connected.iter().find(|placed| &placed.id == machine);
        let joined = self.last_reported(&members, None);
        let labels = self.runner_labels.current();
        let directory = match entries.iter().any(|entry| entry.task.follows().is_some()) {
            true => self.local_directory(daemon).await?,
            false => Directory::default(),
        };
        Ok(decide::offers(entries, own, (&joined, &labels), &directory))
    }

    pub(crate) fn pool_changed(&self) {
        self.pool_changes.0.send_modify(|revision| *revision += 1);
        self.offered.wake.notify_one();
    }

    pub(crate) fn serve_pool_changes(self: &Arc<Self>, mut out: Outgoing) {
        let mut changes = self.pool_changes.0.subscribe();
        tokio::spawn(async move {
            let served = async {
                loop {
                    let revision = *changes.borrow_and_update();
                    write_message(&mut out, &PoolChanged { revision }).await?;
                    tokio::select! {
                        changed = changes.changed() => changed?,
                        () = out.closed() => return Ok(()),
                    }
                }
            };
            let served: Result<()> = served.await;
            out.end(served.err().map(|error| format!("{error:#}")))
                .await;
        });
    }

    pub(crate) async fn keep_following_pool(&self, calls: &Calls) -> std::convert::Infallible {
        loop {
            if let Err(error) = self.follow_pool(calls).await {
                log!("hub: could not follow the hub's pool: {error:#}");
            }
            tokio::time::sleep(RETRY).await;
        }
    }

    async fn follow_pool(&self, calls: &Calls) -> Result<()> {
        let mut messages = Messages::new(calls.stream(Call::FollowPool).await?);
        while messages.next::<PoolChanged>().await?.is_some() {
            self.offered.wake.notify_one();
        }
        bail!("the hub ended the stream of its pool's changes")
    }
}
