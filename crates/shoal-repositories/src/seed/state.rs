use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::time::UnixTime;
use shoal_refs::CommitId;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{OwnedMutexGuard, OwnedRwLockWriteGuard, RwLock, watch};

use shoal_protocol::model::Repository;

use super::waits::{Consumer, SeedWaits};
use crate::{Repositories, daemon::Daemon};

pub type Build = (shoal_refs::CommitId, crate::seed::build::Settings);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Current,
    Behind,
    Building {
        since: UnixTime,
    },
    /// The seed builds nothing until the branch or the settings change.
    Failed,
}

#[derive(Default)]
pub struct Seeds {
    /// Never `Building`.
    found: Mutex<HashMap<RepositoryId, Progress>>,
    building: Mutex<HashMap<RepositoryId, (UnixTime, CommitId)>>,
    failures: Mutex<HashMap<RepositoryId, Build>>,
    /// Repository removal cancels them and waits for them.
    builds: Mutex<HashMap<RepositoryId, Arc<SeedSlot>>>,
    /// The repositories whose last build protection stopped, which wait for
    /// healthy readings to build again.
    stopped: Mutex<std::collections::HashSet<RepositoryId>>,
    spares: tokio::sync::Notify,
    waits: Mutex<SeedWaits>,
    waits_due: tokio::sync::Notify,
    moved: Moved,
    preparing: Mutex<HashMap<SpaceId, Preparation>>,
    pulled: Mutex<HashMap<RepositoryId, std::time::Instant>>,
    /// A step's container of an earlier daemon no longer outlives them.
    refreshed: Mutex<std::collections::HashSet<RepositoryId>>,
    /// The containers run outside the work slice.
    containers: Mutex<HashMap<RepositoryId, ContainerReading>>,
}

struct Moved(watch::Sender<()>);

impl Default for Moved {
    fn default() -> Self {
        Self(watch::Sender::new(()))
    }
}

impl Seeds {
    pub fn slot(&self, repository_id: &RepositoryId) -> Arc<SeedSlot> {
        self.builds
            .lock()
            .expect("seed builds lock")
            .entry(repository_id.to_owned())
            .or_default()
            .clone()
    }

    pub fn progress(&self, repository_id: &RepositoryId) -> Option<Progress> {
        let building = self.building.lock().expect("seed builds lock");
        if let Some((since, _)) = building.get(repository_id) {
            return Some(Progress::Building { since: *since });
        }
        let found = self.found.lock().expect("seed progress lock");
        found.get(repository_id).copied()
    }

    /// The work that starts from it is decided again.
    pub(crate) fn record_progress(&self, repository_id: &RepositoryId, found: Option<Progress>) {
        let mut progress = self.found.lock().expect("seed progress lock");
        match found {
            Some(found) => progress.insert(repository_id.to_owned(), found),
            None => progress.remove(repository_id),
        };
        self.forget_waits(repository_id);
    }

    pub(crate) fn start_building(
        &self,
        repository_id: &RepositoryId,
        (since, commit): (UnixTime, CommitId),
    ) -> Building<'_> {
        let mut building = self.building.lock().expect("seed builds lock");
        building.insert(repository_id.to_owned(), (since, commit));
        drop(building);
        self.forget_waits(repository_id);
        Building {
            seeds: self,
            repository_id: repository_id.to_owned(),
        }
    }

    pub(crate) fn building_commit(&self, repository_id: &RepositoryId) -> Option<CommitId> {
        let building = self.building.lock().expect("seed builds lock");
        building
            .get(repository_id)
            .map(|(_, commit)| commit.clone())
    }

    /// A consumer never decided waits until it is. A decision due wakes
    /// [`Self::waits_due`].
    pub(crate) fn lookup_wait(&self, consumer: Consumer) -> bool {
        let mut waits = self.waits.lock().expect("seed waits lock");
        let awaits = waits.lookup(consumer, std::time::Instant::now());
        if waits.has_due() {
            self.waits_due.notify_one();
        }
        awaits.unwrap_or(true)
    }

    pub(crate) fn take_due_waits(&self) -> Vec<(Consumer, u64)> {
        self.waits.lock().expect("seed waits lock").take_due()
    }

    pub(crate) fn record_wait(&self, consumer: Consumer, generation: u64, awaits: bool) -> bool {
        let mut waits = self.waits.lock().expect("seed waits lock");
        waits.record(consumer, (generation, std::time::Instant::now()), awaits)
    }

    pub async fn waits_due(&self) {
        self.waits_due.notified().await;
    }

    fn forget_waits(&self, repository_id: &RepositoryId) {
        let mut waits = self.waits.lock().expect("seed waits lock");
        waits.forget(repository_id);
        drop(waits);
        self.recheck_waits();
    }

    pub(crate) fn recheck_waits(&self) {
        self.moved.0.send_replace(());
    }

    pub(crate) fn moves(&self) -> watch::Receiver<()> {
        self.moved.0.subscribe()
    }

    pub(crate) fn pending(&self, repository_id: &RepositoryId) -> bool {
        matches!(
            self.progress(repository_id),
            Some(Progress::Behind | Progress::Building { .. })
        )
    }

    /// A stop asked for before then keeps the guard stopped.
    pub(crate) fn preparing(&self, space: &SpaceId) -> Preparing<'_> {
        let mut preparing = self.preparing.lock().expect("seed preparations lock");
        let preparation = preparing.entry(space.clone()).or_default();
        Preparing {
            seeds: self,
            space: space.clone(),
            stop: preparation.stop.clone(),
        }
    }

    pub(crate) fn is_preparing(&self, space: &SpaceId) -> bool {
        let preparing = self.preparing.lock().expect("seed preparations lock");
        preparing
            .get(space)
            .is_some_and(|preparation| preparation.waiting)
    }

    pub(crate) fn stop_preparing(&self, space: &SpaceId) {
        let mut preparing = self.preparing.lock().expect("seed preparations lock");
        preparing
            .entry(space.clone())
            .or_default()
            .stop
            .notify_one();
    }

    pub(crate) fn forget_preparing(&self, space: &SpaceId) {
        let mut preparing = self.preparing.lock().expect("seed preparations lock");
        preparing.remove(space);
    }

    pub(crate) fn failure(&self, repository_id: &RepositoryId) -> Option<Build> {
        let failures = self.failures.lock().expect("seed failures lock");
        failures.get(repository_id).cloned()
    }

    pub(crate) fn want_spare(&self) {
        self.spares.notify_one();
    }

    pub async fn spare_wanted(&self) {
        self.spares.notified().await;
    }

    pub(crate) fn pull_due(&self, repository_id: &RepositoryId) -> bool {
        let pulled = self.pulled.lock().expect("seed pulls lock");
        let last = pulled.get(repository_id).copied();
        super::image::pull_due(last, std::time::Instant::now())
    }

    pub(crate) fn record_pull(&self, repository_id: &RepositoryId) {
        let mut pulled = self.pulled.lock().expect("seed pulls lock");
        pulled.insert(repository_id.to_owned(), std::time::Instant::now());
    }

    /// Records the refresh, so later calls return false.
    pub(crate) fn first_refresh(&self, repository_id: &RepositoryId) -> bool {
        let mut refreshed = self.refreshed.lock().expect("seed refreshes lock");
        refreshed.insert(repository_id.to_owned())
    }

    /// None while one of them has no reading newer than [`STALE_READING`].
    pub fn container_memory(&self, now: Instant) -> Option<u64> {
        let containers = self.containers.lock().expect("seed containers lock");
        total_memory(containers.values(), now)
    }

    pub fn unread_containers(&self, now: Instant) -> Vec<RepositoryId> {
        let containers = self.containers.lock().expect("seed containers lock");
        (containers.iter())
            .filter(|(_, reading)| reading.fresh_bytes(now).is_none())
            .map(|(repository, _)| repository.clone())
            .collect()
    }

    pub(crate) fn record_container(&self, repository_id: &RepositoryId, reading: ContainerReading) {
        let mut containers = self.containers.lock().expect("seed containers lock");
        containers.insert(repository_id.to_owned(), reading);
    }

    pub(crate) fn forget_container(&self, repository_id: &RepositoryId) {
        let mut containers = self.containers.lock().expect("seed containers lock");
        containers.remove(repository_id);
    }

    pub(crate) fn stopped_last(&self, repository_id: &RepositoryId) -> bool {
        self.stopped
            .lock()
            .expect("seed stops lock")
            .contains(repository_id)
    }

    pub(crate) fn record_stop(&self, repository_id: &RepositoryId, stopped: bool) {
        let mut stops = self.stopped.lock().expect("seed stops lock");
        match stopped {
            true => stops.insert(repository_id.to_owned()),
            false => stops.remove(repository_id),
        };
    }

    pub(crate) fn record_result(&self, repository_id: &RepositoryId, failed: Option<Build>) {
        let mut failures = self.failures.lock().expect("seed failures lock");
        match failed {
            Some(build) => failures.insert(repository_id.to_owned(), build),
            None => failures.remove(repository_id),
        };
    }
}

pub(crate) struct Building<'a> {
    seeds: &'a Seeds,
    repository_id: RepositoryId,
}

impl Drop for Building<'_> {
    fn drop(&mut self) {
        let mut building = self.seeds.building.lock().expect("seed builds lock");
        building.remove(&self.repository_id);
        drop(building);
        self.seeds.forget_waits(&self.repository_id);
    }
}

/// Longest a seed container's reading counts for the work's memory, past
/// which the work counts as unread, as a workspace's sample does.
pub(crate) const STALE_READING: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerReading {
    /// No read has succeeded since the container's launch or since the last
    /// one failed.
    Unread,
    Read {
        bytes: u64,
        at: Instant,
    },
}

impl ContainerReading {
    fn fresh_bytes(&self, now: Instant) -> Option<u64> {
        match self {
            Self::Read { bytes, at } if now.duration_since(*at) <= STALE_READING => Some(*bytes),
            Self::Read { .. } | Self::Unread => None,
        }
    }
}

/// None while one is unread or older than [`STALE_READING`], since the work
/// could then hold more than the sample says.
fn total_memory<'a>(
    readings: impl IntoIterator<Item = &'a ContainerReading>,
    now: Instant,
) -> Option<u64> {
    readings.into_iter().try_fold(0u64, |total, reading| {
        Some(total.saturating_add(reading.fresh_bytes(now)?))
    })
}

/// Held while a build runs, and set to cancel it.
pub struct SeedSlot {
    gate: Arc<tokio::sync::Mutex<()>>,
    cancel: watch::Sender<bool>,
    /// Read while a clone of the snapshot's outputs runs, and written while
    /// the snapshot is swapped, which a build does only once it has built,
    /// or deleted.
    snapshot: Arc<RwLock<()>>,
    #[cfg(feature = "test-support")]
    pub fail_next_reset_purge: std::sync::atomic::AtomicBool,
    pub(super) reset: tokio::sync::Mutex<()>,
    spare: tokio::sync::Mutex<()>,
}

impl Default for SeedSlot {
    fn default() -> Self {
        Self {
            gate: Default::default(),
            cancel: watch::channel(false).0,
            snapshot: Default::default(),
            #[cfg(feature = "test-support")]
            fail_next_reset_purge: Default::default(),
            reset: Default::default(),
            spare: Default::default(),
        }
    }
}

impl SeedSlot {
    pub(crate) fn gate(&self) -> &tokio::sync::Mutex<()> {
        &self.gate
    }

    pub(crate) fn cancelled(&self) -> watch::Receiver<bool> {
        self.cancel.subscribe()
    }

    /// Written while the snapshot is swapped or deleted.
    pub fn snapshot(&self) -> &Arc<RwLock<()>> {
        &self.snapshot
    }

    pub(crate) fn spare(&self) -> &tokio::sync::Mutex<()> {
        &self.spare
    }
}

pub struct SeedPause {
    _guard: OwnedMutexGuard<()>,
    slot: Arc<SeedSlot>,
}

impl SeedPause {
    /// Only clones hold the snapshot while builds are paused, so the Git gate may
    /// be held already.
    pub async fn stop(self) -> SeedStop {
        let snapshot = self.slot.snapshot.clone().write_owned().await;
        SeedStop {
            _pause: self,
            _snapshot: snapshot,
        }
    }
}

impl Drop for SeedPause {
    fn drop(&mut self) {
        self.slot.cancel.send_replace(false);
    }
}

pub struct SeedStop {
    _pause: SeedPause,
    _snapshot: OwnedRwLockWriteGuard<()>,
}

impl Repositories {
    pub fn seeds(&self) -> &Seeds {
        &self.seeds
    }

    pub async fn stop_seed_build(&self, repository_id: &RepositoryId) -> SeedStop {
        self.pause_seed_build(repository_id).await.stop().await
    }

    /// New worktrees still clone the snapshot meanwhile. Take it before the Git
    /// gate, which a build takes while holding its own.
    pub async fn pause_seed_build(&self, repository_id: &RepositoryId) -> SeedPause {
        let slot = self.seeds.slot(repository_id);
        slot.cancel.send_replace(true);
        let guard = slot.gate.clone().lock_owned().await;
        SeedPause {
            _guard: guard,
            slot,
        }
    }

    /// `None` while one runs or a step's container that an earlier daemon left
    /// may still run in its worktree.
    pub fn pause_idle_seed(&self, repo: &Repository) -> Option<OwnedMutexGuard<()>> {
        let gate = self
            .seeds
            .slot(&repo.id)
            .gate
            .clone()
            .try_lock_owned()
            .ok()?;
        let launched = super::Layout::of(repo).container_marker().exists();
        (!launched).then_some(gate)
    }

    /// Runs before what the caller does with the worktree or the caches. The
    /// caller holds the seed's gate.
    pub(crate) async fn remove_seed_container(&self, daemon: &dyn Daemon, repo: &Repository) {
        let seed = (&repo.id, &super::Layout::of(repo));
        let runtime = (daemon.containers(), &self.seeds, &*self.notifications as _);
        super::container::remove_leftover(runtime, seed).await;
    }
}

#[derive(Default)]
struct Preparation {
    waiting: bool,
    stop: Arc<tokio::sync::Notify>,
}

pub(crate) struct Preparing<'a> {
    seeds: &'a Seeds,
    space: SpaceId,
    stop: Arc<tokio::sync::Notify>,
}

impl Preparing<'_> {
    pub(crate) fn wait(&self) {
        let mut preparing = self.seeds.preparing.lock().expect("seed preparations lock");
        if let Some(preparation) = preparing.get_mut(&self.space) {
            preparation.waiting = true;
        }
    }

    pub(crate) fn is_waiting(&self) -> bool {
        self.seeds.is_preparing(&self.space)
    }

    /// Resolves even when the stop came before this is awaited.
    pub(crate) async fn stopped(&self) {
        self.stop.notified().await;
    }
}

impl Drop for Preparing<'_> {
    fn drop(&mut self) {
        let mut preparing = self.seeds.preparing.lock().expect("seed preparations lock");
        preparing.remove(&self.space);
    }
}

#[cfg(test)]
mod tests;
