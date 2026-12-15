#[cfg(target_os = "macos")]
mod image;
mod release;
#[cfg(test)]
mod tests;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use shoal_http::Client;

use release::{Release, verify};

#[cfg(any(target_os = "macos", test))]
fn inherit_lock(command: &mut std::process::Command, lock: &fs::File) -> Result<()> {
    // The helper can outlive the installer. Its stdin keeps the same flock until exit.
    command.stdin(lock.try_clone()?);
    Ok(())
}

pub const API_REVISION: u64 = 31;

pub enum Server {
    Running { api_revision: u64 },
    Stopped,
}

#[derive(Debug)]
pub enum Action {
    Reuse {
        staging_error: Option<anyhow::Error>,
    },
    Start {
        binary: PathBuf,
        staging_error: Option<anyhow::Error>,
    },
}

pub async fn prepare(state: &Path, client: &Client, server: Server) -> Result<Action> {
    let release = release::pinned()?;
    select(
        state,
        server,
        &release,
        release::download(client, &release.url),
    )
    .await
}

async fn select(
    state: &Path,
    server: Server,
    release: &Release,
    download: impl Future<Output = Result<Vec<u8>>>,
) -> Result<Action> {
    if let Server::Running { api_revision } = server {
        ensure!(
            api_revision == API_REVISION,
            "incompatible running Rex API revision {api_revision}, Shoal requires {API_REVISION}"
        );
    }
    let cache = state.join("rex/releases");
    let staged = stage(&cache, release, download).await.with_context(|| {
        format!(
            "could not install Rex from {}. Check connectivity and retry the terminal launch",
            release.url
        )
    });
    match server {
        Server::Running { .. } => Ok(Action::Reuse {
            staging_error: staged.err(),
        }),
        Server::Stopped => choose_binary(&cache, &release.compatible, staged).await,
    }
}

async fn choose_binary(
    cache: &Path,
    compatible: &[String],
    staged: Result<PathBuf>,
) -> Result<Action> {
    let error = match staged {
        Ok(binary) => {
            return Ok(Action::Start {
                binary,
                staging_error: None,
            });
        }
        Err(error) => error,
    };
    for hash in compatible {
        let binary = cache.join(hash).join("rex");
        if usable(binary.clone(), hash.clone()).await? {
            return Ok(Action::Start {
                binary,
                staging_error: Some(error),
            });
        }
    }
    Err(error)
}

async fn usable(binary: PathBuf, hash: String) -> Result<bool> {
    tokio::task::spawn_blocking(move || {
        fs::symlink_metadata(&binary)
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o100 != 0)
            && fs::read(binary).is_ok_and(|bytes| verify(&bytes, &hash).is_ok())
    })
    .await
    .map_err(Into::into)
}

async fn stage(
    cache: &Path,
    release: &Release,
    download: impl Future<Output = Result<Vec<u8>>>,
) -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    image::recover(cache.to_owned()).await?;
    let dest = cache.join(&release.binary);
    let binary = dest.join("rex");
    if usable(binary.clone(), release.binary.clone()).await? {
        return Ok(binary);
    }
    #[cfg(target_os = "macos")]
    let cache = cache.to_owned();
    let bytes = download.await?;
    let archive = release.archive.clone();
    let hash = release.binary.clone();
    tokio::task::spawn_blocking(move || {
        verify(&bytes, &archive)?;
        fs::create_dir_all(&dest)?;
        let work = tempfile::tempdir_in(&dest)?;
        fs::write(work.path().join(release::PACKAGE), bytes)?;
        #[cfg(target_os = "macos")]
        image::extract(&cache, work.path())?;
        #[cfg(not(target_os = "macos"))]
        release::extract(work.path())?;
        publish(&work.path().join("rex"), &binary, &hash)?;
        Ok(binary)
    })
    .await?
}

fn publish(source: &Path, binary: &Path, hash: &str) -> Result<()> {
    verify(&fs::read(source)?, hash)?;
    fs::set_permissions(source, fs::Permissions::from_mode(0o700))?;
    fs::rename(source, binary)?;
    Ok(())
}
