//! The pooled starts and CI jobs the hub offers each machine's queue,
//! which admission ranks beside the machine's own entries: the hub's
//! listing of them, the copy a machine keeps of its own, and the hub's word
//! that the pool changed, which has a machine read its offers again at
//! once.
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow, bail};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    directory::Directory,
    link::{Call, Reply},
    pool::{Offer, PoolChanged},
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

/// The offers a machine last read, and what wakes their reading again.
#[derive(Default)]
pub(crate) struct Offered {
    offers: Mutex<Vec<Offer>>,
    pub(super) wake: Notify,
}

/// As the hub: the changes to its pool, counted, which the machines
/// follow.
pub(crate) struct Changes(watch::Sender<u64>);

impl Default for Changes {
    fn default() -> Self {
        Self(watch::Sender::new(0))
    }
}

impl Hub {
    /// The pooled tasks the hub last offered this machine that it has not
    /// bid for: none in no hub, or while it goes dark.
    pub async fn pool_offers(&self) -> Result<Vec<Offer>> {
        let claimed = claims::all(&self.store.state());
        let claimed = |space: &SpaceId| claimed.iter().any(|claimed| &claimed.space == space);
        let offers = self.offered.offers.lock().unwrap().clone();
        Ok((offers.into_iter())
            .filter(|offer| !claimed(&offer.task.space))
            .collect())
    }

    /// Read this machine's offers again and keep those it takes, waking
    /// the queue's admission when they changed.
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

    /// Whether this machine takes `offer` on what only it can judge: a CI
    /// job its runner runs, as it did not pass the job over and runs its
    /// repository's jobs. The hub judged the rest.
    async fn takes_offer(&self, daemon: &dyn Daemon, offer: &Offer) -> Result<bool> {
        let Some(job) = offer.task.job() else {
            return Ok(true);
        };
        match offer.task.request.origin.as_deref() {
            Some(origin) => daemon.pooled_jobs().runs_job(origin, job).await,
            None => Ok(false),
        }
    }

    /// Keep `offers` as this machine's, waking the queue's admission when
    /// they differ from those it had.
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

    /// The pooled tasks the hub offers this machine now.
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

    /// As the hub: the ungranted pooled tasks `machine` takes by its latest
    /// reports, each with how many joined machines take it.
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
        let whereabouts = self.whereabouts(&directory, entries.iter().map(|entry| &entry.task));
        Ok(decide::offers(
            entries,
            own,
            (&joined, &labels),
            &whereabouts,
        ))
    }

    /// As the hub: count a change to its pool, which the machines that
    /// follow it hear of, its own among them.
    pub(crate) fn pool_changed(&self) {
        self.pool_changes.0.send_modify(|revision| *revision += 1);
        self.offered.wake.notify_one();
    }

    /// As the hub: write the changes to its pool on `out`, the stream a
    /// member follows them on: one at once, then one after each change,
    /// until the member stops reading.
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

    /// As a member: read its offers again whenever the hub says its pool
    /// changed, for as long as its link stays open, following again once
    /// [`RETRY`] passes after a failure.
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
