use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use tokio::{sync::Notify, time::Instant};

use anyhow::Result;

use crate::{Runner, log};
use shoal_core::config::repo::runner_labels;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted, records};
use shoal_daemon_base::containers::JobRuntime;
use shoal_daemon_base::jobs::JobStop;
use shoal_protocol::model::RunnerLabels;
use shoal_store::State;

mod backend;
mod bounds;
mod cancels;
pub(crate) mod claimed;
mod claims;
pub(crate) mod containers;
mod costs;
mod disk;
mod ends;
mod held_back;
mod images;
mod jobserver;
mod linked;
mod listing;
mod load;
mod memory;
mod overrun;
pub(crate) mod passed_over;
mod passes;
mod pooled;
mod queue;
mod reach;
pub(crate) mod registration;
mod reports;
pub(crate) mod reruns;
mod single_use;
mod stuck;
mod superseded;
mod taken;
mod untaken;
mod waiting;

pub use claimed::ClaimedJob;
pub use claimed::records::forget_of as forget_claim_of;
pub use claimed::records::spaces as claimed_spaces;
pub use load::JobLoad;
pub use overrun::GRACE;
#[cfg(any(test, feature = "test-support"))]
pub use passes::pass;
pub use passes::run;
pub use pooled::ClaimedHere;
pub use registration::Registration;
pub use registration::records::any_registered as runners_registered;

/// Every change to the claimed jobs and registered runners that
/// [`claimed_spaces`] and [`runners_registered`] read.
pub fn claims_interests() -> [shoal_store::watches::Interest; 2] {
    [
        shoal_store::watches::Interest::all::<claimed::records::ClaimKind>(),
        shoal_store::watches::Interest::all::<registration::records::RegistrationKind>(),
    ]
}
pub use reruns::records::reruns_in;
pub use waiting::queue_job;

impl Runner {
    pub fn jobs(&self) -> &Runners {
        &self.jobs
    }

    /// None while the job is already being claimed.
    pub async fn begin_claim(&self, entry: &QueueEntryId) -> Result<Option<Claim>> {
        let claiming = Wanted::exclusive(ClaimKind::JobClaim, [entry]);
        self.claims.try_take(claiming).await
    }

    pub async fn claiming(&self, entry: &QueueEntryId) -> Result<bool> {
        let held = self.claims.is_claimed(ClaimKind::JobClaim, entry.as_str());
        held.await
    }

    pub fn log_job_stop(&self, job: &ClaimedJob, cause: JobStop, outcome: &str) {
        log!(
            "runner: {} of run {} stopped by {cause}; {outcome}",
            job.job.job.name,
            job.job.run.url
        );
        #[cfg(any(test, feature = "test-support"))]
        (self.jobs.stops.lock().unwrap()).push((job.space_id.clone(), cause));
    }
}

/// How often the runners are checked against the repositories' settings,
/// and the forge's waiting jobs read while none could start.
pub const INTERVAL: Duration = Duration::from_secs(60);
const RUNNER_CHANGE_RETRY_DELAY: Duration = Duration::from_secs(5 * 60);

const PERMITS_BUSY_FOR: Duration = Duration::from_secs(15);

const RUN_READ_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Default, Clone, Copy)]
struct RunCheck {
    read: Option<Instant>,
    finished: Option<Instant>,
}

impl RunCheck {
    fn due(&self, now: Instant) -> bool {
        self.finished.is_none() && read_due(self.read, RUN_READ_INTERVAL, now)
    }
}

fn retry_due(failed: Option<Instant>, now: Instant) -> bool {
    failed.is_none_or(|failed| now.duration_since(failed) >= RUNNER_CHANGE_RETRY_DELAY)
}

fn still_busy(found: Option<Instant>, now: Instant) -> bool {
    found.is_some_and(|found| now.duration_since(found) < PERMITS_BUSY_FOR)
}

fn read_due(read: Option<Instant>, interval: Duration, now: Instant) -> bool {
    read.is_none_or(|read| now.duration_since(read) >= interval)
}

#[derive(Default)]
pub struct Runners {
    disk_stops: Mutex<HashMap<QueueEntryId, disk::Pending>>,
    failures: Mutex<HashMap<RepositoryId, Instant>>,
    permits_busy: Mutex<HashMap<RepositoryId, Instant>>,
    waiting_read: Mutex<Option<Instant>>,
    reported: reports::ReportedJobs,
    stuck: stuck::StuckJobs,
    images: images::JobImages,
    held_back_told: Mutex<Option<shoal_daemon_base::containers::NoWorkspaceContainers>>,
    runs: Mutex<HashMap<QueueEntryId, RunCheck>>,
    /// None where the job's key has too few earlier runs.
    forecasts: Mutex<HashMap<QueueEntryId, Option<shoal_curves::Matcher>>>,
    reruns_read: Mutex<Option<Instant>>,
    /// Admission admitted a job, or one ended.
    wake: Notify,
    /// Held while a claim writes a job's files and while the sweep of
    /// unclaimed directories decides on one.
    job_files: tokio::sync::Mutex<()>,
    changed: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub path: Mutex<Option<std::ffi::OsString>>,
    #[cfg(any(test, feature = "test-support"))]
    pub stops: Mutex<Vec<(shoal_ids::space_ids::SpaceId, JobStop)>>,
}

impl Runners {
    /// Each job's command inherits it.
    pub fn search_path(&self) -> std::ffi::OsString {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(path) = self.path.lock().unwrap().clone() {
            return path;
        }
        shoal_protocol::env::inherited_path().to_owned()
    }

    pub fn due(&self, repository_id: &RepositoryId) -> bool {
        let failed = lock(&self.failures).get(repository_id).copied();
        retry_due(failed, Instant::now())
    }

    pub fn failed(&self, repository_id: &RepositoryId) {
        lock(&self.failures).insert(repository_id.to_owned(), Instant::now());
    }

    pub fn permits_busy(&self, repository_id: &RepositoryId) -> bool {
        let found = lock(&self.permits_busy).get(repository_id).copied();
        still_busy(found, Instant::now())
    }

    pub fn found_permits_busy(&self, repository_id: &RepositoryId) {
        lock(&self.permits_busy).insert(repository_id.to_owned(), Instant::now());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn forget_permits_busy(&self) {
        lock(&self.permits_busy).clear();
    }

    pub fn waiting_jobs_due(&self) -> bool {
        read_due(*lock(&self.waiting_read), INTERVAL, Instant::now())
    }

    pub fn read_waiting_jobs(&self) {
        *lock(&self.waiting_read) = Some(Instant::now());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn age_waiting_read(&self, age: Duration) {
        *lock(&self.waiting_read) = Instant::now().checked_sub(age);
    }

    pub fn take_reruns_read(&self) -> bool {
        let now = Instant::now();
        let mut read = lock(&self.reruns_read);
        let due = read_due(*read, RUN_READ_INTERVAL, now);
        if due {
            *read = Some(now);
        }
        due
    }

    pub fn take_run_read(&self, entry: &QueueEntryId) -> bool {
        let now = Instant::now();
        let mut runs = lock(&self.runs);
        let check = runs.entry(entry.clone()).or_default();
        let due = check.due(now);
        if due {
            check.read = Some(now);
        }
        due
    }

    pub fn run_finished(&self, entry: &QueueEntryId) {
        let mut runs = lock(&self.runs);
        let check = runs.entry(entry.clone()).or_default();
        check.finished.get_or_insert_with(Instant::now);
    }

    pub fn finished_for(&self, entry: &QueueEntryId) -> Option<Duration> {
        lock(&self.runs)
            .get(entry)
            .and_then(|check| check.finished)
            .map(|finished| finished.elapsed())
    }

    pub fn keep_claimed(&self, claimed: &HashSet<QueueEntryId>) {
        lock(&self.runs).retain(|entry, _| claimed.contains(entry));
        self.stuck.keep_claimed(claimed);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn backdate_finished_runs(&self, by: Duration) {
        for check in lock(&self.runs).values_mut() {
            check.finished = check.finished.and_then(|finished| finished.checked_sub(by));
        }
    }

    pub async fn job_files(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.job_files.lock().await
    }

    pub fn wake(&self) {
        self.wake.notify_one();
    }

    pub async fn woken(&self) {
        self.wake.notified().await;
    }

    pub fn settings_changed(&self) {
        self.changed
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.wake();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn take_wake(&self) -> bool {
        use futures_util::FutureExt;
        self.wake.notified().now_or_never().is_some()
    }

    pub fn take_changed(&self) -> bool {
        self.changed
            .swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    pub fn forget_failures(&self) {
        lock(&self.failures).clear();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;

/// The architecture takes the name runners use, such as `arm64`.
fn host_labels(configured: &[String], runtime: Option<&JobRuntime>) -> RunnerLabels {
    let os = std::env::consts::OS;
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        arch => arch,
    };
    RunnerLabels {
        names: runner_labels(configured, os, arch, runtime.is_some()),
        workspace_containers: shoal_daemon_base::containers::workspace_containers(os, runtime)
            .is_ok(),
    }
}

fn claiming(state: &State, entry: &QueueEntryId) -> bool {
    records::held(state, ClaimKind::JobClaim, entry.as_str())
}
