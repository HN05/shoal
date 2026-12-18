use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::Result;
use sha2::{Digest, Sha256};
use shoal_http::Client;
use shoal_subprocess::Run;
use tokio::process::Command;

use crate::{
    env::Environment,
    managed_rex::{
        Action, PROGRAM, Server, release,
        server::{Endpoint, connect_with},
        stage,
    },
};

/// An environment whose `REX_SERVER` points elsewhere, which the server must not inherit.
pub(super) fn environment(root: &Path) -> Environment {
    Environment::default().with([
        ("HOME", root.as_os_str()),
        ("PATH", "/bin:/usr/bin".as_ref()),
        ("SHELL", "/bin/sh".as_ref()),
        ("REX_SERVER", "/personal".as_ref()),
    ])
}

/// Starts the server from `binary`, or reuses the one that runs for `state`, and returns its API
/// revision.
pub(super) async fn start(
    state: &Path,
    binary: &Path,
    env: &Environment,
) -> Result<(Endpoint, u64)> {
    connect_with(state, env, async |server| {
        Ok(match server {
            Server::Stopped => Action::Start {
                binary: binary.to_owned(),
                staging_error: None,
            },
            Server::Running { .. } => Action::Reuse {
                staging_error: None,
            },
        })
    })
    .await
}

pub(super) struct Disposable<'a>(pub &'a Endpoint);

impl Drop for Disposable<'_> {
    fn drop(&mut self) {
        if self.0.socket.exists() {
            let output = std::process::Command::new(&self.0.binary)
                .env_clear()
                .env("HOME", self.0.socket.parent().unwrap())
                .args(["--autostart=false", "--server"])
                .arg(&self.0.socket)
                .args(["server", "stop"])
                .output();
            let _ = shoal_subprocess::checked_output("rex server stop", output);
        }
    }
}

pub(super) async fn request(endpoint: &Endpoint, args: &[&str]) -> Result<Vec<u8>> {
    let mut command = Command::new(&endpoint.binary);
    command
        .env_clear()
        .env("HOME", endpoint.socket.parent().unwrap())
        .args(["--autostart=false", "--server"])
        .arg(&endpoint.socket)
        .args(args);
    let output = Run::new(command)
        .timeout(Duration::from_secs(30))
        .checked()
        .await?;
    Ok(output.stdout)
}

pub(super) async fn disposable_binary(
    root: &Path,
    archive: Option<&std::ffi::OsStr>,
) -> Result<Option<PathBuf>> {
    let cache = root.join("releases");
    let Some(archive) = archive else {
        return installed_fixture(&cache);
    };
    let release = release::pinned()?;
    let download = async {
        if archive == "download" {
            let client = Client::new(&shoal_http::Proxies::default())?;
            release::download(&client, &release.url).await
        } else {
            Ok(fs::read(archive)?)
        }
    };
    stage(&cache, &release, download).await.map(Some)
}

#[cfg(not(target_os = "macos"))]
fn installed_fixture(cache: &Path) -> Result<Option<PathBuf>> {
    let Some(binary) =
        crate::fsutil::executables::find_executable("rex".as_ref(), crate::env::inherited_path())
    else {
        return Ok(None);
    };
    let bytes = fs::read(binary)?;
    let hash = hex::encode(Sha256::digest(&bytes));
    let destination = cache.join(&hash);
    fs::create_dir_all(&destination)?;
    let work = tempfile::tempdir_in(&destination)?;
    fs::write(work.path().join(PROGRAM), bytes)?;
    crate::managed_rex::publish(work.path(), &destination, &hash, &release::Package::Tar)?;
    Ok(Some(destination.join(PROGRAM)))
}

#[cfg(target_os = "macos")]
fn installed_fixture(cache: &Path) -> Result<Option<PathBuf>> {
    let bundle = Path::new("/Applications/Rex.app/Contents/Helpers/Rex Server.rex");
    if !bundle.is_dir() {
        return Ok(None);
    }
    let hash = hex::encode(Sha256::digest(fs::read(bundle.join("Contents/MacOS/rex"))?));
    let destination = cache.join(hash);
    fs::create_dir_all(&destination)?;
    let copy = std::process::Command::new("/usr/bin/ditto")
        .env_clear()
        .arg(bundle)
        .arg(destination.join("Rex Server.app"))
        .output();
    shoal_subprocess::checked_output("copy Rex Server bundle", copy)?;
    Ok(Some(destination.join(PROGRAM)))
}

#[cfg(target_os = "macos")]
pub(super) async fn verify_bundle(binary: &Path) -> Result<()> {
    let bundle = crate::managed_rex::release_dir(binary)?.join("Rex Server.app");
    let mut command = Command::new("/usr/bin/codesign");
    command
        .env_clear()
        .args(["--verify", "--strict", "--verbose=4"])
        .arg(bundle);
    Run::new(command)
        .timeout(Duration::from_secs(60))
        .checked()
        .await?;
    Ok(())
}
