use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::time::UnixTime;
use shoal_refs::CommitId;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
use tokio::sync::{OwnedMutexGuard, OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock, watch};

use shoal_protocol::model::Repository;

use super::waits::{Consumer, SeedWaits};
use crate::{Repositories, daemon::Daemon};

pub type Build = (shoal_refs::CommitId, crate::seed::build::Settings);

/// The seed of one warmed cache of a repository.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SeedKey {
    pub repository: RepositoryId,
    pub cache: String,
}

impl SeedKey {
    pub fn new(repository: &RepositoryId, cache: &str) -> Self {
        Self {
            repository: repository.clone(),
            cache: cache.to_owned(),
        }
    }
}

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
    found: Mutex<HashMap<SeedKey, Progress>>,
    building: Mutex<HashMap<SeedKey, (UnixTime, CommitId)>>,
    failures: Mutex<HashMap<SeedKey, Build>>,
    /// Repository removal cancels them and waits for them.
    builds: Mutex<HashMap<SeedKey, Arc<SeedSlot>>>,
    repositories: Mutex<HashMap<RepositoryId, Arc<RepositoryLocks>>>,
    /// The seeds whose last build protection stopped, which wait for
    /// healthy readings to build again.
    stopped: Mutex<std::collections::HashSet<SeedKey>>,
    spares: tokio::sync::Notify,
    waits: Mutex<SeedWaits>,
    waits_due: tokio::sync::Notify,
    moved: Moved,
    preparing: Mutex<HashMap<SpaceId, Preparation>>,
    pulled: Mutex<HashMap<RepositoryId, std::time::Instant>>,
    /// A step's container of an earlier daemon no longer outlives them.
    refreshed: Mutex<std::collections::HashSet<SeedKey>>,
    /// The containers run outside the work slice.
    containers: Mutex<HashMap<SeedKey, ContainerReading>>,
}

struct Moved(watch::Sender<()>);

impl Default for Moved {
    fn default() -> Self {
        Self(watch::Sender::new(()))
    }
}

impl Seeds {
    pub fn slot(&self, key: &SeedKey) -> Arc<SeedSlot> {
        let repository = self.repository_locks(&key.repository);
        self.builds
            .lock()
            .expect("seed builds lock")
            .entry(key.to_owned())
            .or_insert_with(|| RepositoryLocks::add_slot(&repository))
            .clone()
    }

    fn repository_locks(&self, repository: &RepositoryId) -> Arc<RepositoryLocks> {
        let mut repositories = self.repositories.lock().expect("seed repositories lock");
        repositories.entry(repository.clone()).or_default().clone()
    }

    /// Each of the repository's seeds the daemon knows, with its progress.
    pub fn progresses(&self, repository: &RepositoryId) -> Vec<(String, Progress)> {
        let keys: std::collections::BTreeSet<SeedKey> = {
            // In the order `progress` takes them.
            let building = self.building.lock().expect("seed builds lock");
            let found = self.found.lock().expect("seed progress lock");
            (found.keys().chain(building.keys()))
                .filter(|key| key.repository == *repository)
                .cloned()
                .collect()
        };
        (keys.into_iter())
            .filter_map(|key| Some((key.cache.clone(), self.progress(&key)?)))
            .collect()
    }

    /// The repository's seeds whose build waits or runs.
    pub(crate) fn pending_of(&self, repository: &RepositoryId) -> Vec<SeedKey> {
        let keys: Vec<SeedKey> = {
            // In the order `progress` takes them.
            let building = self.building.lock().expect("seed builds lock");
            let found = self.found.lock().expect("seed progress lock");
            (found.keys().chain(building.keys()))
                .filter(|key| key.repository == *repository)
                .cloned()
                .collect()
        };
        let mut pending: Vec<_> = keys.into_iter().filter(|key| self.pending(key)).collect();
        pending.sort();
        pending.dedup();
        pending
    }

    pub fn progress(&self, key: &SeedKey) -> Option<Progress> {
        let building = self.building.lock().expect("seed builds lock");
        if let Some((since, _)) = building.get(key) {
            return Some(Progress::Building { since: *since });
        }
        let found = self.found.lock().expect("seed progress lock");
        found.get(key).copied()
    }

    /// The work that starts from it is decided again.
    pub(crate) fn record_progress(&self, key: &SeedKey, found: Option<Progress>) {
        let mut progress = self.found.lock().expect("seed progress lock");
        match found {
            Some(found) => progress.insert(key.to_owned(), found),
            None => progress.remove(key),
        };
        self.forget_waits(key);
    }

    pub(crate) fn start_building(
        &self,
        key: &SeedKey,
        (since, commit): (UnixTime, CommitId),
    ) -> Building<'_> {
        let mut building = self.building.lock().expect("seed builds lock");
        building.insert(key.to_owned(), (since, commit));
        drop(building);
        self.forget_waits(key);
        Building {
            seeds: self,
            key: key.to_owned(),
        }
    }

    pub(crate) fn building_commit(&self, key: &SeedKey) -> Option<CommitId> {
        let building = self.building.lock().expect("seed builds lock");
        building.get(key).map(|(_, commit)| commit.clone())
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

    fn forget_waits(&self, key: &SeedKey) {
        let mut waits = self.waits.lock().expect("seed waits lock");
        waits.forget(key);
        drop(waits);
        self.recheck_waits();
    }

    pub(crate) fn recheck_waits(&self) {
        self.moved.0.send_replace(());
    }

    pub(crate) fn moves(&self) -> watch::Receiver<()> {
        self.moved.0.subscribe()
    }

    pub(crate) fn pending(&self, key: &SeedKey) -> bool {
        matches!(
            self.progress(key),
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

    pub(crate) fn preparing_for(&self, space: &SpaceId) -> Vec<String> {
        let preparing = self.preparing.lock().expect("seed preparations lock");
        (preparing.get(space)).map_or_else(Vec::new, |preparation| preparation.waiting.clone())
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

    pub(crate) fn failure(&self, key: &SeedKey) -> Option<Build> {
        let failures = self.failures.lock().expect("seed failures lock");
        failures.get(key).cloned()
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
    pub(crate) fn first_refresh(&self, key: &SeedKey) -> bool {
        let mut refreshed = self.refreshed.lock().expect("seed refreshes lock");
        refreshed.insert(key.to_owned())
    }

    /// None while one of them has no reading newer than [`STALE_READING`].
    pub fn container_memory(&self, now: Instant) -> Option<u64> {
        let containers = self.containers.lock().expect("seed containers lock");
        total_memory(containers.values(), now)
    }

    pub fn unread_containers(&self, now: Instant) -> Vec<RepositoryId> {
        let containers = self.containers.lock().expect("seed containers lock");
        let mut unread: Vec<_> = (containers.iter())
            .filter(|(_, reading)| reading.fresh_bytes(now).is_none())
            .map(|(key, _)| key.repository.clone())
            .collect();
        unread.sort();
        unread.dedup();
        unread
    }

    pub(crate) fn record_container(&self, key: &SeedKey, reading: ContainerReading) {
        let mut containers = self.containers.lock().expect("seed containers lock");
        containers.insert(key.to_owned(), reading);
    }

    pub(crate) fn forget_container(&self, key: &SeedKey) {
        let mut containers = self.containers.lock().expect("seed containers lock");
        containers.remove(key);
    }

    pub(crate) fn stopped_last(&self, key: &SeedKey) -> bool {
        self.stopped.lock().expect("seed stops lock").contains(key)
    }

    pub(crate) fn record_stop(&self, key: &SeedKey, stopped: bool) {
        let mut stops = self.stopped.lock().expect("seed stops lock");
        match stopped {
            true => stops.insert(key.to_owned()),
            false => stops.remove(key),
        };
    }

    pub(crate) fn record_result(&self, key: &SeedKey, failed: Option<Build>) {
        let mut failures = self.failures.lock().expect("seed failures lock");
        match failed {
            Some(build) => failures.insert(key.to_owned(), build),
            None => failures.remove(key),
        };
    }
}

pub(crate) struct Building<'a> {
    seeds: &'a Seeds,
    key: SeedKey,
}

impl Drop for Building<'_> {
    fn drop(&mut self) {
        let mut building = self.seeds.building.lock().expect("seed builds lock");
        building.remove(&self.key);
        drop(building);
        self.seeds.forget_waits(&self.key);
    }
}

/// What every seed of a repository takes, so that pausing or stopping the
/// repository's seeds reaches those that start meanwhile too.
#[derive(Default)]
struct RepositoryLocks {
    slots: Mutex<RepositorySlots>,
    /// Read while one of its seeds plans or runs a build, written while its
    /// builds are paused.
    builds: Arc<RwLock<()>>,
    /// Read while a seed's snapshots are read or changed, written while its
    /// seeds are stopped.
    snapshots: Arc<RwLock<()>>,
}

/// The slots of a repository's seeds, and whether a pause of their builds
/// waits or holds, so a slot that starts meanwhile starts cancelled and the
/// pause's end reaches it too.
#[derive(Default)]
struct RepositorySlots {
    paused: bool,
    slots: Vec<Weak<SeedSlot>>,
}

impl RepositoryLocks {
    fn add_slot(repository: &Arc<Self>) -> Arc<SeedSlot> {
        let mut slots = repository.slots.lock().expect("seed slots lock");
        let slot = Arc::new(SeedSlot::of(repository.clone()));
        slot.cancel.send_replace(slots.paused);
        slots.slots.retain(|slot| slot.strong_count() > 0);
        slots.slots.push(Arc::downgrade(&slot));
        slot
    }

    /// Cancels the builds of every slot while paused.
    fn set_paused(&self, paused: bool) {
        let mut slots = self.slots.lock().expect("seed slots lock");
        slots.paused = paused;
        for slot in slots.slots.iter().filter_map(Weak::upgrade) {
            slot.cancel.send_replace(paused);
        }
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
    repository: Arc<RepositoryLocks>,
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

impl SeedSlot {
    fn of(repository: Arc<RepositoryLocks>) -> Self {
        Self {
            repository,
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
    /// Held while a refresh plans or runs a build, which a pause of the
    /// repository's builds waits for.
    pub(crate) async fn lock_build(&self) -> BuildLock {
        let gate = self.gate.clone().lock_owned().await;
        let repository = self.repository.builds.clone().read_owned().await;
        BuildLock {
            _gate: gate,
            _repository: repository,
        }
    }

    pub(crate) fn cancelled(&self) -> watch::Receiver<bool> {
        self.cancel.subscribe()
    }

    /// Cancel this seed's build and keep its snapshots from readers, as
    /// before the seed's removal, while the repository's other seeds go on.
    pub(crate) async fn stop(self: &Arc<Self>) -> SlotStop {
        self.cancel.send_replace(true);
        let build = self.lock_build().await;
        let snapshot = self.write_snapshot().await;
        SlotStop {
            slot: self.clone(),
            _build: build,
            _snapshot: snapshot,
        }
    }

    /// Held while the snapshots are read, such as by a clone.
    pub async fn read_snapshot(&self) -> SnapshotLock {
        let repository = self.repository.snapshots.clone().read_owned().await;
        let snapshot = self.snapshot.clone().read_owned().await;
        SnapshotLock {
            _repository: repository,
            _read: Some(snapshot),
            _write: None,
        }
    }

    pub(crate) fn try_read_snapshot(&self) -> Option<SnapshotLock> {
        let repository = self.repository.snapshots.clone().try_read_owned().ok()?;
        let snapshot = self.snapshot.clone().try_read_owned().ok()?;
        Some(SnapshotLock {
            _repository: repository,
            _read: Some(snapshot),
            _write: None,
        })
    }

    /// Held while the snapshot is swapped or deleted.
    pub async fn write_snapshot(&self) -> SnapshotLock {
        let repository = self.repository.snapshots.clone().read_owned().await;
        let snapshot = self.snapshot.clone().write_owned().await;
        SnapshotLock {
            _repository: repository,
            _read: None,
            _write: Some(snapshot),
        }
    }

    pub(crate) fn try_write_snapshot(&self) -> Option<SnapshotLock> {
        let repository = self.repository.snapshots.clone().try_read_owned().ok()?;
        let snapshot = self.snapshot.clone().try_write_owned().ok()?;
        Some(SnapshotLock {
            _repository: repository,
            _read: None,
            _write: Some(snapshot),
        })
    }

    pub(crate) fn spare(&self) -> &tokio::sync::Mutex<()> {
        &self.spare
    }
}

pub(crate) struct SlotStop {
    slot: Arc<SeedSlot>,
    _build: BuildLock,
    _snapshot: SnapshotLock,
}

impl Drop for SlotStop {
    fn drop(&mut self) {
        self.slot.cancel.send_replace(false);
    }
}

pub(crate) struct BuildLock {
    _gate: OwnedMutexGuard<()>,
    _repository: OwnedRwLockReadGuard<()>,
}

pub struct SnapshotLock {
    _repository: OwnedRwLockReadGuard<()>,
    _read: Option<OwnedRwLockReadGuard<()>>,
    _write: Option<OwnedRwLockWriteGuard<()>>,
}

/// No build of the repository's seeds runs while it is held.
pub struct SeedPause {
    _builds: OwnedRwLockWriteGuard<()>,
    repository: Arc<RepositoryLocks>,
}

impl SeedPause {
    /// Only clones hold the snapshots while builds are paused, so the Git gate
    /// may be held already.
    pub async fn stop(self) -> SeedStop {
        let snapshots = self.repository.snapshots.clone().write_owned().await;
        SeedStop {
            _pause: self,
            _snapshots: snapshots,
        }
    }
}

impl Drop for SeedPause {
    fn drop(&mut self) {
        self.repository.set_paused(false);
    }
}

/// Nothing reads or changes the repository's seeds while it is held.
pub struct SeedStop {
    _pause: SeedPause,
    _snapshots: OwnedRwLockWriteGuard<()>,
}

impl Repositories {
    pub fn seeds(&self) -> &Seeds {
        &self.seeds
    }

    pub async fn stop_seed_build(&self, repository_id: &RepositoryId) -> SeedStop {
        self.pause_seed_build(repository_id).await.stop().await
    }

    /// Pause the builds of every seed of the repository. New worktrees still
    /// clone the snapshots meanwhile. Take it before the Git gate, which a
    /// build takes while holding its own.
    pub async fn pause_seed_build(&self, repository_id: &RepositoryId) -> SeedPause {
        let repository = self.seeds.repository_locks(repository_id);
        repository.set_paused(true);
        let builds = repository.builds.clone().write_owned().await;
        SeedPause {
            _builds: builds,
            repository,
        }
    }

    /// `None` while a build of one of the repository's seeds runs or a
    /// step's container that an earlier daemon left may still run in a seed
    /// worktree.
    pub fn pause_idle_seed(&self, repo: &Repository) -> Option<OwnedRwLockWriteGuard<()>> {
        let repository = self.seeds.repository_locks(&repo.id);
        let builds = repository.builds.clone().try_write_owned().ok()?;
        let layouts = super::SeedDir::of(repo).layouts().ok()?;
        let launched = (layouts.iter()).any(|layout| layout.container_marker().exists());
        (!launched).then_some(builds)
    }

    /// Those of every seed of the repository, whose builds the caller
    /// stopped.
    pub(crate) async fn remove_seed_containers(&self, daemon: &dyn Daemon, repo: &Repository) {
        let seeds = super::SeedDir::of(repo);
        let layouts = shoal_core::fsutil::off_runtime::run(move || seeds.layouts()).await;
        for layout in layouts.unwrap_or_default() {
            self.remove_seed_container(daemon, repo, &layout).await;
        }
    }

    /// Runs before what the caller does with the worktree or the caches. The
    /// caller holds the seed's build lock.
    pub(crate) async fn remove_seed_container(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &super::Layout,
    ) {
        let seed = (&repo.id, layout);
        let runtime = (daemon.containers(), &self.seeds, &*self.notifications as _);
        super::container::remove_leftover(runtime, seed).await;
    }
}

#[derive(Default)]
struct Preparation {
    /// The caches whose seed builds it waits for, all at once.
    waiting: Vec<String>,
    stop: Arc<tokio::sync::Notify>,
}

pub(crate) struct Preparing<'a> {
    seeds: &'a Seeds,
    space: SpaceId,
    stop: Arc<tokio::sync::Notify>,
}

impl Preparing<'_> {
    pub(crate) fn wait(&self, caches: &[String]) {
        let mut preparing = self.seeds.preparing.lock().expect("seed preparations lock");
        if let Some(preparation) = preparing.get_mut(&self.space) {
            preparation.waiting = caches.to_vec();
        }
    }

    pub(crate) fn waits_for(&self) -> Vec<String> {
        self.seeds.preparing_for(&self.space)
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
