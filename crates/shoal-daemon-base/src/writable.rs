use std::{io, path::Path, time::Duration};

use anyhow::{Context, Result, anyhow};
use tokio::sync::oneshot;

/// Long enough for a disk to wake.
const LIMIT: Duration = Duration::from_secs(30);

pub async fn ensure_writable(directory: &Path) -> Result<()> {
    within_limit(directory, LIMIT, create_file).await
}

/// Runs on a thread left behind past `limit`: a blocked `open` cannot be
/// interrupted, and a detached thread keeps neither the request nor the
/// daemon's shutdown waiting.
async fn within_limit(
    directory: &Path,
    limit: Duration,
    operation: impl FnOnce(&Path) -> io::Result<()> + Send + 'static,
) -> Result<()> {
    let (sender, receiver) = oneshot::channel();
    let target = directory.to_owned();
    std::thread::Builder::new()
        .name("shoal-access-check".to_owned())
        .spawn(move || {
            let _ = sender.send(operation(&target));
        })
        .context("start the file access check")?;
    let cannot_write = || format!("the Shoal daemon cannot write to {}", directory.display());
    match tokio::time::timeout(limit, receiver).await {
        Ok(Ok(result)) => result.with_context(cannot_write),
        Ok(Err(_)) => Err(anyhow!("the file access check stopped")).with_context(cannot_write),
        Err(_) => Err(anyhow!(
            "creating a file there did not finish within {} seconds; macOS may not have given the daemon access to that volume",
            limit.as_secs()
        ))
        .with_context(cannot_write),
    }
}

fn create_file(directory: &Path) -> io::Result<()> {
    let existing = directory
        .ancestors()
        .find(|path| path.exists())
        .unwrap_or(directory);
    let file = existing.join(format!(".shoal-access-{}", uuid::Uuid::new_v4()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)?;
    std::fs::remove_file(file)
}

#[cfg(test)]
mod tests;
