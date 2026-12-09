//! Filesystem reads on Tokio's blocking pool. A read on a volume whose file
//! access stalls waits in the kernel, where no time limit can interrupt it;
//! on the blocking pool it holds no runtime thread, so other tasks keep
//! running and a caller's time limit still ends the wait for it.
use std::path::{Path, PathBuf};

use anyhow::Result;

pub async fn run<T: Send + 'static>(
    read: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(read).await?
}

pub async fn run_io<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T> {
    Ok(tokio::task::spawn_blocking(work).await??)
}

pub async fn exists(path: &Path) -> Result<bool> {
    let path = path.to_owned();
    run(move || Ok(path.exists())).await
}

pub async fn try_exists(path: &Path) -> Result<bool> {
    let path = path.to_owned();
    run(move || Ok(path.try_exists()?)).await
}

pub async fn is_dir(path: &Path) -> Result<bool> {
    let path = path.to_owned();
    run(move || Ok(path.is_dir())).await
}

pub async fn canonicalize(path: &Path) -> Result<PathBuf> {
    let path = path.to_owned();
    run(move || Ok(std::fs::canonicalize(path)?)).await
}
