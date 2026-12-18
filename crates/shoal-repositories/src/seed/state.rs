//! What the daemon keeps in memory about each repository's seed builds,
//! and the guards that keep them out of a repository.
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

/// The build of a seed: the commit and the settings it was built with.
pub type Build = (shoal_refs::CommitId, crate::seed::build::Settings);

/// Where a repository's seed stands against its default branch's tip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// Its snapshot holds the tip's build under the current settings.
    Current,
    /// Its snapshot holds another build, or none, and a build of the tip
    /// waits for its admission.
    Behind,
    /// A build of the tip runs, since `since`.
    Building { since: UnixTime },
    /// The tip's build failed, so the seed builds nothing until the branch
    /// or the settings change.
    Failed,
}

#[derive(Default)]
pub struct Seeds {
    /// Where each repository's seed stood when its last refresh or build
    /// looked, never `Building`.
    found: Mutex<HashMap<RepositoryId, Progress>>,
    /// When each running build began, and the commit it builds.
    building: Mutex<HashMap<RepositoryId, (UnixTime, CommitId)>>,
    /// The build that last failed, per repository.
    failures: Mutex<HashMap<RepositoryId, Build>>,
    /// Running seed builds, which repository removal cancels and waits for.
    builds: Mutex<HashMap<RepositoryId, Arc<SeedSlot>>>,
    /// The repositories whose last build protection stopped, which wait
    /// for healthy readings to build again.
    stopped: Mutex<std::collections::HashSet<RepositoryId>>,
    /// Woken when a snapshot needs a spare.
    spares: tokio::sync::Notify,
    /// Whether work that starts from a seed waits for its pending build.
    waits: Mutex<SeedWaits>,
    /// Woken when a lookup found a consumer to decide.
    waits_due: tokio::sync::Notify,
    /// Told whenever a seed's snapshots or pending build may have changed.
    moved: Moved,
    /// The workspaces whose preparation checks or waits for their seed's
    /// pending build.
    preparing: Mutex<HashMap<SpaceId, Preparation>>,
    /// When a refresh last pulled the image of each repository's seed.
    pulled: Mutex<HashMap<RepositoryId, std::time::Instant>>,
    /// The repositories whose seed this daemon has refreshed since it
    /// started, which a step's container of an earlier daemon no longer
    /// outlives.
    refreshed: Mutex<std::collections::HashSet<RepositoryId>>,
    /// The latest reading of the running step's container of each
    /// repository's seed, which runs outside the work slice.
    containers: Mutex<HashMap<RepositoryId, ContainerReading>>,
}

struct Moved(watch::Sender<()>);

impl Default for Moved {
    fn default() -> Self {
        Self(watch::Sender::new(()))
    }
}

impl Seeds {
    /// The repository's build slot.
    pub fn slot(&self, repository_id: &RepositoryId) -> Arc<SeedSlot> {
        self.builds
            .lock()
            .expect("seed builds lock")
            .entry(repository_id.to_owned())
            .or_default()
            .clone()
    }

    /// Where the repository's seed stands, none where it has no seed or
    /// no refresh looked yet.
    pub fn progress(&self, repository_id: &RepositoryId) -> Option<Progress> {
        let building = self.building.lock().expect("seed builds lock");
        if let Some((since, _)) = building.get(repository_id) {
            return Some(Progress::Building { since: *since });
        }
        let found = self.found.lock().expect("seed progress lock");
        found.get(repository_id).copied()
    }

    /// Remember where the repository's seed stands, none once it has none.
    /// Its snapshots or its pending build may have changed, so the work
    /// that starts from it is decided again.
    pub(crate) fn record_progress(&self, repository_id: &RepositoryId, found: Option<Progress>) {
        let mut progress = self.found.lock().expect("seed progress lock");
        match found {
            Some(found) => progress.insert(repository_id.to_owned(), found),
            None => progress.remove(repository_id),
        };
        self.forget_waits(repository_id);
    }

    /// Count the repository's seed as building `commit` from `since` until
    /// the returned guard drops.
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

    /// The commit the repository's running build builds.
    pub(crate) fn building_commit(&self, repository_id: &RepositoryId) -> Option<CommitId> {
        let building = self.building.lock().expect("seed builds lock");
        building
            .get(repository_id)
            .map(|(_, commit)| commit.clone())
    }

    /// Whether `consumer` waits for its seed's pending build, as last
    /// decided, or until it is decided when it never was. A decision due
    /// wakes [`Self::waits_due`].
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

    /// Resolves once a lookup found a consumer to decide since the last
    /// wait, or at once when one did.
    pub async fn waits_due(&self) {
        self.waits_due.notified().await;
    }

    fn forget_waits(&self, repository_id: &RepositoryId) {
        let mut waits = self.waits.lock().expect("seed waits lock");
        waits.forget(repository_id);
        drop(waits);
        self.moved.0.send_replace(());
    }

    /// Changes each time a seed's snapshots or pending build may have
    /// changed.
    pub(crate) fn moves(&self) -> watch::Receiver<()> {
        self.moved.0.subscribe()
    }

    /// Whether a build of the repository's seed waits for admission or
    /// runs.
    pub(crate) fn pending(&self, repository_id: &RepositoryId) -> bool {
        matches!(
            self.progress(repository_id),
            Some(Progress::Behind | Progress::Building { .. })
        )
    }

    /// Count the preparation of `space` as checking its seed's pending
    /// build until the returned guard drops. A stop asked for before then
    /// keeps the guard stopped.
    pub(crate) fn preparing(&self, space: &SpaceId) -> Preparing<'_> {
        let mut preparing = self.preparing.lock().expect("seed preparations lock");
        let preparation = preparing.entry(space.clone()).or_default();
        Preparing {
            seeds: self,
            space: space.clone(),
            stop: preparation.stop.clone(),
        }
    }

    /// Whether the preparation of `space` waits for its seed's pending
    /// build.
    pub(crate) fn is_preparing(&self, space: &SpaceId) -> bool {
        let preparing = self.preparing.lock().expect("seed preparations lock");
        preparing
            .get(space)
            .is_some_and(|preparation| preparation.waiting)
    }

    /// Have the preparation of `space` stop checking or waiting for its
    /// seed's pending build, now or once it starts to.
    pub(crate) fn stop_preparing(&self, space: &SpaceId) {
        let mut preparing = self.preparing.lock().expect("seed preparations lock");
        preparing
            .entry(space.clone())
            .or_default()
            .stop
            .notify_one();
    }

    /// Forget a stop that no preparation of `space` took.
    pub(crate) fn forget_preparing(&self, space: &SpaceId) {
        let mut preparing = self.preparing.lock().expect("seed preparations lock");
        preparing.remove(space);
    }

    /// The repository's build that last failed.
    pub(crate) fn failure(&self, repository_id: &RepositoryId) -> Option<Build> {
        let failures = self.failures.lock().expect("seed failures lock");
        failures.get(repository_id).cloned()
    }

    /// Have the spare task refill spares: a workspace took one, or a new
    /// snapshot has none.
    pub(crate) fn want_spare(&self) {
        self.spares.notify_one();
    }

    /// Wait until [`Self::want_spare`] asks for a refill, or return at once
    /// when it asked since the last wait.
    pub async fn spare_wanted(&self) {
        self.spares.notified().await;
    }

    /// Whether a refresh of the repository's seed pulls its image again.
    pub(crate) fn pull_due(&self, repository_id: &RepositoryId) -> bool {
        let pulled = self.pulled.lock().expect("seed pulls lock");
        let last = pulled.get(repository_id).copied();
        super::image::pull_due(last, std::time::Instant::now())
    }

    /// Remember that a refresh pulled the image of the repository's seed now.
    pub(crate) fn record_pull(&self, repository_id: &RepositoryId) {
        let mut pulled = self.pulled.lock().expect("seed pulls lock");
        pulled.insert(repository_id.to_owned(), std::time::Instant::now());
    }

    /// Whether this is the first refresh of the repository's seed since the
    /// daemon started, which counts it refreshed.
    pub(crate) fn first_refresh(&self, repository_id: &RepositoryId) -> bool {
        let mut refreshed = self.refreshed.lock().expect("seed refreshes lock");
        refreshed.insert(repository_id.to_owned())
    }

    /// The memory the running seed containers hold together at `now`, or
    /// none while one of them has no reading newer than [`STALE_READING`].
    pub fn container_memory(&self, now: Instant) -> Option<u64> {
        let containers = self.containers.lock().expect("seed containers lock");
        total_memory(containers.values(), now)
    }

    /// The repositories whose running seed container has no reading newer
    /// than [`STALE_READING`] at `now`, which leave the work unread.
    pub fn unread_containers(&self, now: Instant) -> Vec<RepositoryId> {
        let containers = self.containers.lock().expect("seed containers lock");
        (containers.iter())
            .filter(|(_, reading)| reading.fresh_bytes(now).is_none())
            .map(|(repository, _)| repository.clone())
            .collect()
    }

    /// Keep the latest reading of the step's container of the repository's
    /// seed, which runs from its launch until [`Self::forget_container`].
    pub(crate) fn record_container(&self, repository_id: &RepositoryId, reading: ContainerReading) {
        let mut containers = self.containers.lock().expect("seed containers lock");
        containers.insert(repository_id.to_owned(), reading);
    }

    /// Forget the step's container of the repository's seed, which is gone.
    pub(crate) fn forget_container(&self, repository_id: &RepositoryId) {
        let mut containers = self.containers.lock().expect("seed containers lock");
        containers.remove(repository_id);
    }

    /// Whether protection stopped the repository's last build.
    pub(crate) fn stopped_last(&self, repository_id: &RepositoryId) -> bool {
        self.stopped
            .lock()
            .expect("seed stops lock")
            .contains(repository_id)
    }

    /// Remember whether protection stopped the repository's last build.
    pub(crate) fn record_stop(&self, repository_id: &RepositoryId, stopped: bool) {
        let mut stops = self.stopped.lock().expect("seed stops lock");
        match stopped {
            true => stops.insert(repository_id.to_owned()),
            false => stops.remove(repository_id),
        };
    }

    /// Remember the build that failed, or forget an earlier failure.
    pub(crate) fn record_result(&self, repository_id: &RepositoryId, failed: Option<Build>) {
        let mut failures = self.failures.lock().expect("seed failures lock");
        match failed {
            Some(build) => failures.insert(repository_id.to_owned(), build),
            None => failures.remove(repository_id),
        };
    }
}

/// Counts a repository's seed as building until it drops.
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

/// What the latest read of a running seed container found.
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
    /// The bytes it read, none while it is unread or older than
    /// [`STALE_READING`] at `now`.
    fn fresh_bytes(&self, now: Instant) -> Option<u64> {
        match self {
            Self::Read { bytes, at } if now.duration_since(*at) <= STALE_READING => Some(*bytes),
            Self::Read { .. } | Self::Unread => None,
        }
    }
}

/// The memory `readings` count together at `now`, or none while one is
/// unread or older than [`STALE_READING`], since the work could then hold
/// more than the sample says.
fn total_memory<'a>(
    readings: impl IntoIterator<Item = &'a ContainerReading>,
    now: Instant,
) -> Option<u64> {
    readings.into_iter().try_fold(0u64, |total, reading| {
        Some(total.saturating_add(reading.fresh_bytes(now)?))
    })
}

/// One repository's seed build: held while a build runs, and set to cancel it.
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
    /// Held while a build runs.
    pub(crate) fn gate(&self) -> &tokio::sync::Mutex<()> {
        &self.gate
    }

    /// Whether the running build should stop.
    pub(crate) fn cancelled(&self) -> watch::Receiver<bool> {
        self.cancel.subscribe()
    }

    /// Read while a clone of the snapshot's outputs runs, and written while
    /// it is swapped or deleted.
    pub fn snapshot(&self) -> &Arc<RwLock<()>> {
        &self.snapshot
    }

    /// Held while a new worktree takes the spare.
    pub(crate) fn spare(&self) -> &tokio::sync::Mutex<()> {
        &self.spare
    }
}

/// Keeps seed builds out of a repository; dropping it allows them again.
pub struct SeedPause {
    _guard: OwnedMutexGuard<()>,
    slot: Arc<SeedSlot>,
}

impl SeedPause {
    /// Keep spare refills and clones of the snapshot out too, once those
    /// under way end. Only clones hold the snapshot while builds are
    /// paused, so the Git gate may be held already.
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

/// Keeps seed builds, spare refills and clones of the snapshot out of a
/// repository; dropping it allows them again.
pub struct SeedStop {
    _pause: SeedPause,
    _snapshot: OwnedRwLockWriteGuard<()>,
}

impl Repositories {
    /// What the daemon keeps of the repositories' seed builds.
    pub fn seeds(&self) -> &Seeds {
        &self.seeds
    }

    /// [`Self::pause_seed_build`], then [`SeedPause::stop`].
    pub async fn stop_seed_build(&self, repository_id: &RepositoryId) -> SeedStop {
        self.pause_seed_build(repository_id).await.stop().await
    }

    /// Stop the repository's seed build, if one runs, and keep new ones out
    /// until the returned guard drops, while new worktrees still clone the
    /// snapshot. Take it before the Git gate, which a build takes while
    /// holding its own.
    pub async fn pause_seed_build(&self, repository_id: &RepositoryId) -> SeedPause {
        let slot = self.seeds.slot(repository_id);
        slot.cancel.send_replace(true);
        let guard = slot.gate.clone().lock_owned().await;
        SeedPause {
            _guard: guard,
            slot,
        }
    }

    /// Keep the seed builds of `repo` from starting until the returned
    /// guard drops, or `None` while one runs or a step's container that an
    /// earlier daemon left may still run in its worktree.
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

    /// Remove the step's container that a build in the seed worktree of
    /// `repo` started and an earlier daemon's end left running, on the API
    /// it recorded, before what the caller does with the worktree or the
    /// caches. The caller holds the seed's gate.
    pub(crate) async fn remove_seed_container(&self, daemon: &dyn Daemon, repo: &Repository) {
        let seed = (&repo.id, &super::Layout::of(repo));
        let runtime = (daemon.containers(), &self.seeds, &*self.notifications as _);
        super::container::remove_leftover(runtime, seed).await;
    }
}

/// A preparation that checks or waits for its seed's pending build.
#[derive(Default)]
struct Preparation {
    waiting: bool,
    stop: Arc<tokio::sync::Notify>,
}

/// Counts a workspace's preparation as checking its seed's pending build
/// while it lives.
pub(crate) struct Preparing<'a> {
    seeds: &'a Seeds,
    space: SpaceId,
    stop: Arc<tokio::sync::Notify>,
}

impl Preparing<'_> {
    /// Count the preparation as waiting for the build from now on.
    pub(crate) fn wait(&self) {
        let mut preparing = self.seeds.preparing.lock().expect("seed preparations lock");
        if let Some(preparation) = preparing.get_mut(&self.space) {
            preparation.waiting = true;
        }
    }

    pub(crate) fn is_waiting(&self) -> bool {
        self.seeds.is_preparing(&self.space)
    }

    /// Resolves once something asks the preparation to stop, even before
    /// this is awaited.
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
