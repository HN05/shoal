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

/// Git answers a check of a directory it can read within seconds, even under
/// load.
pub const LIMIT: Duration = Duration::from_secs(30);

/// Lets each cleanup sweep recheck a stalled directory once while its other
/// checks skip it.
pub const RECHECK_AFTER: Duration = Duration::from_secs(20);

const INTERRUPTED: &str = "Interrupted system call";

#[derive(Default)]
pub struct FileAccess {
    stalls: Mutex<BTreeMap<PathBuf, Stalled>>,
    running: Mutex<Running>,
}

struct Stalled {
    report: AccessStall,
    checked: Instant,
    rechecking: bool,
}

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
    /// Boxed, so the operations that nest checks, such as removal, hold a
    /// pointer rather than each check on their stack.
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

    /// A worktree deleted meanwhile answers with Git's error, so its cleanup
    /// goes on.
    pub async fn sweep_skips(&self, notifications: &Notifications, path: &Path) -> bool {
        if self.stalled(path).is_none() {
            return false;
        }
        let head = crate::git::revision(path, "HEAD", crate::git::run);
        let _ = self.checked(notifications, path, head).await;
        self.stalled(path).is_some()
    }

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

    pub fn stalled(&self, path: &Path) -> Option<AccessStall> {
        lock(&self.stalls)
            .get(&directory(path))
            .map(|stalled| stalled.report.clone())
    }

    pub fn stalls(&self) -> Vec<AccessStall> {
        lock(&self.stalls)
            .values()
            .map(|stalled| stalled.report.clone())
            .collect()
    }

    pub fn waiting(&self) -> Option<(PathBuf, Duration)> {
        lock(&self.running)
            .checks
            .values()
            .min_by_key(|(_, started)| *started)
            .map(|(path, started)| (path.clone(), started.elapsed()))
    }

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
    pub fn stall_rechecking(&self, path: &Path) {
        let directory = directory(path);
        self.record(directory.clone(), path, "did not finish".to_owned());
        if let Some(stalled) = lock(&self.stalls).get_mut(&directory) {
            stalled.rechecking = true;
        }
    }

    pub fn recover_at(&self, path: &Path) {
        self.recover(&directory(path));
    }
}

#[cfg(not(any(test, feature = "test-support")))]
async fn within_limit<T>(check: impl Future<Output = T>) -> Option<T> {
    tokio::time::timeout(LIMIT, check).await.ok()
}

/// Tests leave out the time the machine stalls, which holds every process on a
/// loaded runner alike, so that no healthy check blames its directory for it.
#[cfg(any(test, feature = "test-support"))]
async fn within_limit<T>(check: impl Future<Output = T>) -> Option<T> {
    shoal_core::test_support::stalls::within(LIMIT, check).await
}

/// Found from the path alone, since reading the filesystem could stall too.
fn directory(path: &Path) -> PathBuf {
    path.parent().unwrap_or(path).to_owned()
}

fn interrupted(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == io::ErrorKind::Interrupted)
            || cause.to_string().contains(INTERRUPTED)
    })
}

pub fn stalled_check(error: &anyhow::Error) -> bool {
    error.downcast_ref::<TimedOut>().is_some()
}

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
