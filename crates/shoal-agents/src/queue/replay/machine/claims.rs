//! Which replayed work holds which exclusive caches. Paused work keeps those
//! it claimed.
use std::collections::HashSet;

use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::rank::Dependency;
use shoal_schedule::{
    exclusive::{Granted, Need, WhenBusy, eligible, grant},
    snapshot::{CommandRef, CommandWait},
    warmth::AwaitedWarming,
};

use super::{Arrival, Machine, State, Work};
use crate::queue::waits::WaitKind;

type RepositoryCache = (Option<RepositoryId>, String);

impl Work {
    /// The exclusive caches it holds now.
    fn holds_caches(&self) -> impl Iterator<Item = RepositoryCache> {
        let live = matches!(self.state, State::Running { .. }) || self.paused();
        let caches = live.then_some(&self.claimed).into_iter().flatten();
        caches.map(|cache| (self.arrival.repository.clone(), cache.clone()))
    }

    fn named(&self) -> CommandRef {
        CommandRef {
            id: self.arrival.id.clone(),
            space: self.arrival.space.clone(),
            label: self.arrival.id.to_string(),
        }
    }

    /// The exclusive caches it claims as it starts, none where it resumes.
    fn claims(&self) -> Vec<Need<RepositoryCache>> {
        if self.paused() {
            return Vec::new();
        }
        (self.arrival.exclusive.iter())
            .map(|need| Need {
                cache: (self.arrival.repository.clone(), need.cache.clone()),
                when_busy: need.when_busy,
            })
            .collect()
    }
}

impl Arrival {
    /// Whether it waits for the holder of the exclusive cache.
    fn waits_for(&self, (repository, cache): &RepositoryCache) -> bool {
        *repository == self.repository
            && (self.exclusive.iter())
                .any(|need| need.when_busy == WhenBusy::Wait && need.cache == *cache)
    }
}

impl Machine {
    fn held_caches(&self) -> HashSet<RepositoryCache> {
        self.work.iter().flat_map(Work::holds_caches).collect()
    }

    /// The work of `ready`, in rank order, that may claim its exclusive caches.
    pub(super) fn claimable<'a>(&self, ready: Vec<&'a Work>) -> Vec<&'a Work> {
        let needs: Vec<_> = ready.iter().map(|work| work.claims()).collect();
        (ready.into_iter().zip(eligible(&self.held_caches(), &needs)))
            .filter(|(_, eligible)| eligible.is_ok())
            .map(|(work, _)| work)
            .collect()
    }

    /// The caches the work `id` holds once it starts now.
    pub(super) fn claim_for(&self, id: &QueueEntryId) -> Vec<String> {
        let Some(work) = self.work.iter().find(|work| work.arrival.id == *id) else {
            return Vec::new();
        };
        if work.paused() {
            return work.claimed.clone();
        }
        let needs = work.claims();
        let granted = grant(&self.held_caches(), &needs).unwrap_or_default();
        (needs.into_iter().zip(granted))
            .filter(|(_, granted)| *granted == Granted::Held)
            .map(|(need, _)| need.cache.1)
            .collect()
    }

    /// The waits of waiting work for the exclusive caches commands hold.
    pub(super) fn cache_waits(&self) -> Vec<CommandWait> {
        let holders = || {
            self.work
                .iter()
                .filter(|work| work.arrival.kind == WaitKind::Command)
        };
        let waiting = (self.work.iter()).filter(|work| work.waiting() && !work.paused());
        waiting
            .flat_map(|waiter| {
                let held = |holder: &&Work| {
                    (holder.holds_caches()).any(|cache| waiter.arrival.waits_for(&cache))
                };
                holders().filter(held).map(|holder| CommandWait {
                    waiter: waiter.named(),
                    holder: holder.named(),
                    dependency: Dependency::Cache,
                })
            })
            .collect()
    }

    /// The warmings that hold exclusive caches `arrival` waits for.
    pub(super) fn warmings_ahead(&self, arrival: &Arrival) -> Vec<AwaitedWarming> {
        (self.work.iter())
            .filter(|work| work.arrival.id != arrival.id)
            .filter(|work| work.holds_caches().any(|cache| arrival.waits_for(&cache)))
            .filter_map(Work::warmed)
            .map(|cache| AwaitedWarming {
                cache: cache.to_owned(),
                until: None,
            })
            .collect()
    }
}
