//! The CI jobs this machine runs, and what the runner keeps between passes.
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
mod superseded;
mod taken;
mod untaken;
mod waiting;

pub use claimed::ClaimedJob;
pub use claimed::records::forget_of as forget_claim_of;
pub use claimed::records::spaces as claimed_spaces;
pub use load::JobLoad;
pub use overrun::GRACE;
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

    /// Record the claiming of the admitted job `entry`, unless one runs.
    pub async fn begin_claim(&self, entry: &QueueEntryId) -> Result<Option<Claim>> {
        let claiming = Wanted::exclusive(ClaimKind::JobClaim, [entry]);
        self.claims.try_take(claiming).await
    }

    /// Whether the job `entry` is being claimed.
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
/// How long a repository whose runner could not change waits to try again.
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

/// How long a repository's jobs wait after its permit pool was full.
const PERMITS_BUSY_FOR: Duration = Duration::from_secs(15);

/// How often the run of a running job is read on its forge.
const RUN_READ_INTERVAL: Duration = Duration::from_secs(60);

/// What the forge said about the run of a running job.
#[derive(Default, Clone, Copy)]
struct RunCheck {
    /// When it was last read.
    read: Option<Instant>,
    /// When it was first found finished.
    finished: Option<Instant>,
}

impl RunCheck {
    /// Whether the run is to be read at `now`: one found finished stays
    /// so, and one read a moment ago waits.
    fn due(&self, now: Instant) -> bool {
        self.finished.is_none() && read_due(self.read, RUN_READ_INTERVAL, now)
    }
}

/// Whether a repository whose runner last failed to change at `failed`
/// may be tried again at `now`.
fn retry_due(failed: Option<Instant>, now: Instant) -> bool {
    failed.is_none_or(|failed| now.duration_since(failed) >= RETRY_AFTER)
}

/// Whether a permit pool found full at `found` still counts as full at
/// `now`.
fn still_busy(found: Option<Instant>, now: Instant) -> bool {
    found.is_some_and(|found| now.duration_since(found) < PERMITS_BUSY_FOR)
}

/// Whether a read last made at `read`, made every `interval`, is due at
/// `now`.
fn read_due(read: Option<Instant>, interval: Duration, now: Instant) -> bool {
    read.is_none_or(|read| now.duration_since(read) >= interval)
}

/// What the runner keeps between passes: when each repository's runner last
/// failed to change or found its permits all held, and the jobs being claimed.
#[derive(Default)]
pub struct Runners {
    disk_stops: Mutex<HashMap<QueueEntryId, disk::Pending>>,
    failures: Mutex<HashMap<RepositoryId, Instant>>,
    permits_busy: Mutex<HashMap<RepositoryId, Instant>>,
    /// When the forge's waiting jobs were last read.
    waiting_read: Mutex<Option<Instant>>,
    /// The waiting jobs this machine's polls reported to the hub's pool.
    reported: reports::ReportedJobs,
    /// The images of the jobs in their workspace's containers.
    images: images::JobImages,
    /// Why the runner last told the user it left a job to other runners.
    held_back_told: Mutex<Option<shoal_daemon_base::containers::NoWorkspaceContainers>>,
    /// The runs of the running jobs, by queue entry.
    runs: Mutex<HashMap<QueueEntryId, RunCheck>>,
    /// The matching of each running job's curve against its key's earlier
    /// runs, by queue entry; none where its key has too few.
    forecasts: Mutex<HashMap<QueueEntryId, Option<shoal_curves::Matcher>>>,
    /// When the runs of the jobs waiting to rerun were last read.
    reruns_read: Mutex<Option<Instant>>,
    /// Admission admitted a job, or one ended.
    wake: Notify,
    /// Held while a claim writes a job's files and while the sweep of
    /// unclaimed directories decides on one.
    job_files: tokio::sync::Mutex<()>,
    /// A repository's settings changed since the runners were checked.
    changed: std::sync::atomic::AtomicBool,
    /// The `PATH` tests find the runner's program on instead of the process's.
    #[cfg(any(test, feature = "test-support"))]
    pub path: Mutex<Option<std::ffi::OsString>>,
    /// The workspace of each job whose stop Shoal's log recorded, with what
    /// stopped it, for tests, which do not read the log.
    #[cfg(any(test, feature = "test-support"))]
    pub stops: Mutex<Vec<(shoal_ids::space_ids::SpaceId, JobStop)>>,
}

impl Runners {
    /// The `PATH` the runner's program is found on: the daemon's, which
    /// each job's command inherits.
    pub fn search_path(&self) -> std::ffi::OsString {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(path) = self.path.lock().unwrap().clone() {
            return path;
        }
        shoal_protocol::env::inherited_path().to_owned()
    }

    /// Whether `repository_id`'s runner may be tried again.
    pub fn due(&self, repository_id: &RepositoryId) -> bool {
        let failed = lock(&self.failures).get(repository_id).copied();
        retry_due(failed, Instant::now())
    }

    pub fn failed(&self, repository_id: &RepositoryId) {
        lock(&self.failures).insert(repository_id.to_owned(), Instant::now());
    }

    /// Whether `repository_id`'s permit pool was full a moment ago.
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

    /// Whether the forge's waiting jobs are due for a read whether or not
    /// one could start.
    pub fn waiting_jobs_due(&self) -> bool {
        read_due(*lock(&self.waiting_read), INTERVAL, Instant::now())
    }

    pub fn read_waiting_jobs(&self) {
        *lock(&self.waiting_read) = Some(Instant::now());
    }

    /// Make the last read of the forge's waiting jobs `age` old.
    #[cfg(any(test, feature = "test-support"))]
    pub fn age_waiting_read(&self, age: Duration) {
        *lock(&self.waiting_read) = Instant::now().checked_sub(age);
    }

    /// Whether the runs of the jobs waiting to rerun are to be read, which
    /// marks them read: as often as a running job's run.
    pub fn take_reruns_read(&self) -> bool {
        let now = Instant::now();
        let mut read = lock(&self.reruns_read);
        let due = read_due(*read, RUN_READ_INTERVAL, now);
        if due {
            *read = Some(now);
        }
        due
    }

    /// Whether the run of the running job `entry` is to be read, which
    /// marks it read: one found finished stays so, and one read a moment
    /// ago waits.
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

    /// The forge reported the run of the running job `entry` finished.
    pub fn run_finished(&self, entry: &QueueEntryId) {
        let mut runs = lock(&self.runs);
        let check = runs.entry(entry.clone()).or_default();
        check.finished.get_or_insert_with(Instant::now);
    }

    /// How long ago the forge reported the run of the running job `entry`
    /// finished, if it did.
    pub fn finished_for(&self, entry: &QueueEntryId) -> Option<Duration> {
        lock(&self.runs)
            .get(entry)
            .and_then(|check| check.finished)
            .map(|finished| finished.elapsed())
    }

    /// Forget what is kept of the jobs other than `claimed`.
    pub fn keep_claimed(&self, claimed: &HashSet<QueueEntryId>) {
        lock(&self.runs).retain(|entry, _| claimed.contains(entry));
    }

    /// Take each run found finished to have finished `by` earlier.
    #[cfg(any(test, feature = "test-support"))]
    pub fn backdate_finished_runs(&self, by: Duration) {
        for check in lock(&self.runs).values_mut() {
            check.finished = check.finished.and_then(|finished| finished.checked_sub(by));
        }
    }

    /// The lock over the runner's job directories.
    pub async fn job_files(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.job_files.lock().await
    }

    /// Run the runner's pass now.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    pub async fn woken(&self) {
        self.wake.notified().await;
    }

    /// Check the runners against the repositories' settings now, as after
    /// an edit of a repository's local config.
    pub fn settings_changed(&self) {
        self.changed
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.wake();
    }

    /// Whether a pass was asked for since the last call.
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_wake(&self) -> bool {
        use futures_util::FutureExt;
        self.wake.notified().now_or_never().is_some()
    }

    pub fn take_changed(&self) -> bool {
        self.changed
            .swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    /// Try every repository again, as after the user changed the config.
    pub fn forget_failures(&self) {
        lock(&self.failures).clear();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;

/// The `runs-on` labels the runner takes jobs on for `configured` on this
/// machine, whose architecture takes the name runners use, such as
/// `arm64`, and whose container runtime is `runtime`, if any.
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

/// Whether the job `entry` is being claimed, read in its reader's
/// transaction.
fn claiming(state: &State, entry: &QueueEntryId) -> bool {
    records::held(state, ClaimKind::JobClaim, entry.as_str())
}
