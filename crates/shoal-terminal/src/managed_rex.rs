mod config;
mod release;
mod server;

pub use config::{apply, check_layers};

pub use server::{Endpoint, connect, running};
#[cfg(test)]
pub(crate) mod fixture;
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
use shoal_rex::API_REVISION;

pub(crate) const PROGRAM: &str = if cfg!(target_os = "macos") {
    release::MAC_PROGRAM
} else {
    "rex"
};

pub(crate) fn release_dir(binary: &Path) -> Result<&Path> {
    ensure!(
        binary.ends_with(PROGRAM),
        "invalid managed Rex path {}",
        binary.display()
    );
    binary
        .ancestors()
        .nth(Path::new(PROGRAM).components().count())
        .context("missing Rex release directory")
}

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
        let binary = cache.join(hash).join(PROGRAM);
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
    let dest = cache.join(&release.binary);
    let binary = dest.join(release.package.program());
    if usable(binary.clone(), release.binary.clone()).await?
        && release.package.verify_resources(&dest).is_ok()
    {
        return Ok(binary);
    }
    let package = release.package.clone();
    let bytes = download.await?;
    let archive = release.archive.clone();
    let hash = release.binary.clone();
    tokio::task::spawn_blocking(move || {
        verify(&bytes, &archive)?;
        fs::create_dir_all(&dest)?;
        let work = tempfile::tempdir_in(&dest)?;
        package.extract(&bytes, work.path())?;
        publish(work.path(), &dest, &hash, &package)?;
        Ok(binary)
    })
    .await?
}

fn publish(work: &Path, dest: &Path, hash: &str, package: &release::Package) -> Result<()> {
    let source = work.join(package.program());
    verify(&fs::read(&source)?, hash)?;
    package.verify_resources(work)?;
    fs::set_permissions(&source, fs::Permissions::from_mode(0o700))?;
    for resource in package.resources() {
        publish_file(work, dest, resource.path)?;
    }
    publish_file(work, dest, package.program())
}

fn publish_file(work: &Path, dest: &Path, relative: &str) -> Result<()> {
    let target = dest.join(relative);
    fs::create_dir_all(target.parent().unwrap())?;
    fs::rename(work.join(relative), target)?;
    Ok(())
}
