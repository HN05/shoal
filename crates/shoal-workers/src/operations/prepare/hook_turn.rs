use std::fs::{File, OpenOptions, TryLockError};
use std::future::Future;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use backon::ExponentialBuilder;
use shoal_retry::Delays;

const LOCK: &str = "shoal-post-setup.lock";

fn turn_retries() -> ExponentialBuilder {
    ExponentialBuilder::default()
        .with_min_delay(Duration::from_millis(100))
        .with_max_delay(Duration::from_secs(2))
}

/// One worker's turn to run a worktree's post-setup hook, which ends when
/// it is dropped or its process exits.
#[derive(Debug)]
pub(super) struct HookTurn {
    _lock: File,
}

/// Wait for the turn to run the post-setup hook of the worktree whose Git
/// directory is `git_dir`, and return none once `stop` completes first.
/// `held` runs once, before the wait, when another worker holds the turn. A
/// worker that outlived its daemon holds the turn while its hook runs, so
/// the worker that repeats the step never runs the hook beside it.
pub(super) async fn take(
    git_dir: &Path,
    held: impl Future<Output = Result<()>>,
    stop: impl Future<Output = ()>,
) -> Result<Option<HookTurn>> {
    let path = git_dir.join(LOCK);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("open {}", path.display()))?;
    let mut delays = Delays::new(turn_retries());
    let mut held = Some(held);
    tokio::pin!(stop);
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(Some(HookTurn { _lock: lock })),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(error)) => {
                return Err(error).with_context(|| format!("lock {}", path.display()));
            }
        }
        if let Some(held) = held.take() {
            held.await?;
        }
        tokio::select! {
            biased;
            () = &mut stop => return Ok(None),
            () = tokio::time::sleep(delays.take()) => {}
        }
    }
}

#[cfg(test)]
mod tests;
