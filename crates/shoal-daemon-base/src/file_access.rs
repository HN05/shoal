//! Directories whose file access stalls, which `docs/design/repositories.md`
//! explains. A check that runs out of time or is interrupted records the
//! directory holding its path as stalled, and later checks of paths there
//! skip it until a recheck finishes.
use std::{
    collections::BTreeMap,
    fmt, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use anyhow::Result;
use futures_util::future::BoxFuture;
use tokio::time::Instant;

use super::{
    alerts::NewAlert,
    log,
    notifications::{About, AlertKind, Notifications},
};
use crate::protocol::{AccessStall, PRIVACY_PROMPT};

/// A check still running after this long counts as stalled. Git answers a
/// check of a directory it can read within seconds, even under load.
pub const LIMIT: Duration = Duration::from_secs(30);

/// A stalled directory is checked again this long after its last check, so
/// each cleanup sweep rechecks it once while its other checks skip it.
pub const RECHECK_AFTER: Duration = Duration::from_secs(20);

/// What a process reports when the kernel interrupts its wait on file access.
const INTERRUPTED: &str = "Interrupted system call";

/// The stalled directories, and the checks running now.
#[derive(Default)]
pub struct FileAccess {
    stalls: Mutex<BTreeMap<PathBuf, Stalled>>,
    running: Mutex<Running>,
}

struct Stalled {
    report: AccessStall,
    checked: Instant,
    /// Whether a recheck runs now, which the directory's other checks leave to.
    rechecking: bool,
}

/// A recheck of a stalled directory, which lets another start when dropped.
struct Recheck<'a> {
    access: &'a FileAccess,
    directory: PathBuf,
}

impl Drop for Recheck<'_> {
    fn drop(&mut self) {
        if let Some(stalled) = lock(&self.access.stalls).get_mut(&self.directory) {
            stalled.rechecking = false;
        }
    }
}

#[derive(Default)]
struct Running {
    next: u64,
    checks: BTreeMap<u64, (PathBuf, Instant)>,
}

/// A running check, which leaves [`FileAccess::waiting`] when dropped.
struct RunningCheck<'a> {
    access: &'a FileAccess,
    id: u64,
}

impl Drop for RunningCheck<'_> {
    fn drop(&mut self) {
        lock(&self.access.running).checks.remove(&self.id);
    }
}

impl FileAccess {
    /// Run `check` of `path` under the time limit, and tell the user once
    /// when its directory stalls. Boxed, so the operations that nest
    /// checks, such as removal, hold a pointer rather than each check on
    /// their stack.
    pub fn checked<'a, T: Send + 'a>(
        &'a self,
        notifications: &'a Notifications,
        path: &'a Path,
        check: impl Future<Output = Result<T>> + Send + 'a,
    ) -> BoxFuture<'a, Result<T>> {
        Box::pin(async move {
            let (result, stall) = self.check(path, check).await;
            if let Some(stall) = stall {
                let kind = AlertKind::AccessStalled;
                let alert = NewAlert::shoal(kind, About::default(), stall.message());
                notifications.notify_user(alert).await;
            }
            result
        })
    }

    /// Whether the cleanup sweep skips `path`: file access in its directory
    /// stalled, and reading HEAD there, as a recheck when one is due, does
    /// not show it answers. A worktree deleted meanwhile answers with Git's
    /// error, so its cleanup goes on.
    pub async fn sweep_skips(&self, notifications: &Notifications, path: &Path) -> bool {
        if self.stalled(path).is_none() {
            return false;
        }
        let head = crate::git::revision(path, "HEAD", crate::git::run);
        let _ = self.checked(notifications, path, head).await;
        self.stalled(path).is_some()
    }

    /// Run `check` of `path` within [`LIMIT`], unless its directory stalled
    /// within [`RECHECK_AFTER`] or another check rechecks it. A check that
    /// runs out or is interrupted fails with the stall; any other outcome
    /// shows the directory answers. The stall comes back too when the
    /// directory was not stalled before.
    async fn check<T>(
        &self,
        path: &Path,
        check: impl Future<Output = Result<T>>,
    ) -> (Result<T>, Option<AccessStall>) {
        let directory = directory(path);
        let _recheck = match self.reserve(&directory) {
            Ok(recheck) => recheck,
            Err(stall) => return (Err(TimedOut(stall).into()), None),
        };
        let running = self.start(path);
        let outcome = within_limit(check).await;
        drop(running);
        let (error, reason) = match outcome {
            Some(Err(error)) if interrupted(&error) => (Some(error), "was interrupted".to_owned()),
            Some(result) => {
                self.recover(&directory);
                return (result, None);
            }
            None => (
                None,
                format!("did not finish within {}", log::elapsed(LIMIT)),
            ),
        };
        let (stall, new) = self.record(directory, path, reason);
        let error = match error {
            Some(error) => error.context(TimedOut(stall.clone())),
            None => TimedOut(stall.clone()).into(),
        };
        (Err(error), new.then_some(stall))
    }

    /// The stall of `path`'s directory, however long ago it was checked.
    pub fn stalled(&self, path: &Path) -> Option<AccessStall> {
        lock(&self.stalls)
            .get(&directory(path))
            .map(|stalled| stalled.report.clone())
    }

    /// Every stalled directory.
    pub fn stalls(&self) -> Vec<AccessStall> {
        lock(&self.stalls)
            .values()
            .map(|stalled| stalled.report.clone())
            .collect()
    }

    /// The path of the check that has run longest, and for how long.
    pub fn waiting(&self) -> Option<(PathBuf, Duration)> {
        lock(&self.running)
            .checks
            .values()
            .min_by_key(|(_, started)| *started)
            .map(|(path, started)| (path.clone(), started.elapsed()))
    }

    /// Whether a check in `directory` may run: refused with the stall while
    /// the directory stalled recently or another check rechecks it, and
    /// otherwise the recheck of a stalled directory it reserves.
    fn reserve(&self, directory: &Path) -> Result<Option<Recheck<'_>>, AccessStall> {
        let mut stalls = lock(&self.stalls);
        let Some(stalled) = stalls.get_mut(directory) else {
            return Ok(None);
        };
        if stalled.rechecking || stalled.checked.elapsed() < RECHECK_AFTER {
            return Err(stalled.report.clone());
        }
        stalled.rechecking = true;
        Ok(Some(Recheck {
            access: self,
            directory: directory.to_owned(),
        }))
    }

    fn start(&self, path: &Path) -> RunningCheck<'_> {
        let mut running = lock(&self.running);
        let id = running.next;
        running.next += 1;
        running.checks.insert(id, (path.to_owned(), Instant::now()));
        RunningCheck { access: self, id }
    }

    /// Record that a check of `path` in `directory` stalled, keeping the
    /// first report of a stall that goes on. Returns the report and whether
    /// the directory was not stalled before.
    fn record(&self, directory: PathBuf, path: &Path, reason: String) -> (AccessStall, bool) {
        let mut stalls = lock(&self.stalls);
        if let Some(stalled) = stalls.get_mut(&directory) {
            stalled.checked = Instant::now();
            return (stalled.report.clone(), false);
        }
        let report = AccessStall {
            directory: directory.clone(),
            path: path.to_owned(),
            since: crate::time::UnixTime::now(),
            reason,
        };
        log!("{}", report.message());
        stalls.insert(
            directory,
            Stalled {
                report: report.clone(),
                checked: Instant::now(),
                rechecking: false,
            },
        );
        (report, true)
    }

    fn recover(&self, directory: &Path) {
        if lock(&self.stalls).remove(directory).is_some() {
            log!("file access in {} answers again", directory.display());
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl FileAccess {
    /// Record `path`'s directory as stalled with a recheck still waiting, so
    /// every check there skips it however long the test runs.
    pub fn stall_rechecking(&self, path: &Path) {
        let directory = directory(path);
        self.record(directory.clone(), path, "did not finish".to_owned());
        if let Some(stalled) = lock(&self.stalls).get_mut(&directory) {
            stalled.rechecking = true;
        }
    }

    /// Record that access in `path`'s directory answers again.
    pub fn recover_at(&self, path: &Path) {
        self.recover(&directory(path));
    }
}

#[cfg(not(any(test, feature = "test-support")))]
async fn within_limit<T>(check: impl Future<Output = T>) -> Option<T> {
    tokio::time::timeout(LIMIT, check).await.ok()
}

/// Tests leave out the time the machine stalls, which holds every process on
/// a loaded runner alike, so that no healthy check blames its directory for it.
#[cfg(any(test, feature = "test-support"))]
async fn within_limit<T>(check: impl Future<Output = T>) -> Option<T> {
    shoal_core::test_support::stalls::within(LIMIT, check).await
}

/// The directory holding `path`, such as a repository's directory of
/// workspaces, whose other paths a stall there likely holds too. It is found
/// from the path alone, since reading the filesystem could stall too. A root
/// stands for itself.
fn directory(path: &Path) -> PathBuf {
    path.parent().unwrap_or(path).to_owned()
}

/// Whether `error` says the kernel interrupted a wait, as it ends one on a
/// stalled file access.
fn interrupted(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == io::ErrorKind::Interrupted)
            || cause.to_string().contains(INTERRUPTED)
    })
}

/// Whether `error` is the failure of a check its directory's stall ended or
/// skipped, which only time fixes and the daemon reports to the user.
pub fn stalled_check(error: &anyhow::Error) -> bool {
    error.downcast_ref::<TimedOut>().is_some()
}

/// The failure of a check its directory's stall ended or skipped, which the
/// daemon reports to the user on its own.
#[derive(Debug)]
struct TimedOut(AccessStall);

impl fmt::Display for TimedOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "file access in {} timed out; try again",
            self.0.directory.display()
        )?;
        match PRIVACY_PROMPT {
            Some(prompt) => write!(f, ". If it keeps timing out, {prompt}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for TimedOut {}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
