mod config;
mod launch;
#[cfg(test)]
mod tests;

use std::{
    fs::{self, File, OpenOptions, TryLockError},
    os::unix::fs::{DirBuilderExt, FileTypeExt},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use shoal_http::Client;
use shoal_subprocess::Run;
use tokio::{net::UnixStream, process::Command};

use super::{API_REVISION, Action, Server, prepare, usable};
use crate::env::Environment;

#[derive(Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub binary: PathBuf,
    pub socket: PathBuf,
}

pub async fn connect(state: &Path, client: &Client, env: &Environment) -> Result<Endpoint> {
    let (endpoint, revision) =
        connect_with(state, env, |server| prepare(state, client, server)).await?;
    ensure!(
        revision == API_REVISION,
        "Rex reported API revision {revision}, expected {API_REVISION}"
    );
    Ok(endpoint)
}

pub(super) async fn connect_with(
    state: &Path,
    env: &Environment,
    select: impl AsyncFnOnce(Server) -> Result<Action>,
) -> Result<(Endpoint, u64)> {
    let root = state.join("rex");
    let _start = startup_lock(root.clone()).await?;
    let socket = root.join("control");
    ensure!(
        socket.to_str().is_some(),
        "the Rex socket path is not UTF-8"
    );
    match claim(&root)? {
        Claim::Running(hash) => {
            let endpoint = Endpoint::running(&root, socket, hash).await?;
            let api_revision = endpoint.revision().await.context(
                "the dedicated Rex server still holds its lock but is unreachable. Retry the launch",
            )?;
            let action = select(Server::Running { api_revision }).await?;
            if let Action::Reuse {
                staging_error: Some(error),
            } = action
            {
                eprintln!("warning: keeping the running Rex server: {error:#}");
            }
            Ok((endpoint, api_revision))
        }
        Claim::Stopped(lock) => {
            let action = select(Server::Stopped).await?;
            let Action::Start {
                binary,
                staging_error,
            } = action
            else {
                unreachable!("a stopped server cannot be reused")
            };
            if let Some(error) = staging_error {
                eprintln!("warning: starting a previous Rex release: {error:#}");
            }
            let endpoint = Endpoint { binary, socket };
            let plan = launch::Planned::new(&endpoint, lock).await?;
            let revision = plan.start(state, &root, env).await?;
            Ok((endpoint, revision))
        }
    }
}

/// The server that runs for `state`, without starting one.
pub async fn running(state: &Path) -> Result<Option<Endpoint>> {
    let root = state.join("rex");
    if !root.is_dir() {
        return Ok(None);
    }
    let _start = startup_lock(root.clone()).await?;
    match claim(&root)? {
        Claim::Running(hash) => Endpoint::running(&root, root.join("control"), hash)
            .await
            .map(Some),
        Claim::Stopped(_) => Ok(None),
    }
}

async fn startup_lock(root: PathBuf) -> Result<File> {
    tokio::task::spawn_blocking(move || {
        create_root(&root)?;
        let file = lock_file(&root.join("start.lock"))?;
        file.lock()?;
        Ok(file)
    })
    .await?
}

pub(super) fn create_root(root: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root)?;
    ensure!(
        root.symlink_metadata()?.is_dir(),
        "invalid Rex directory {}",
        root.display()
    );
    Ok(())
}

fn lock_file(path: &Path) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .with_context(|| format!("open Rex lock {}", path.display()))
}

enum Claim {
    Running(String),
    Stopped(File),
}

fn claim(root: &Path) -> Result<Claim> {
    let path = root.join("server.lock");
    let file = lock_file(&path)?;
    match file.try_lock() {
        Ok(()) => Ok(Claim::Stopped(file)),
        Err(TryLockError::WouldBlock) => Ok(Claim::Running(fs::read_to_string(path)?)),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

impl Endpoint {
    async fn running(root: &Path, socket: PathBuf, hash: String) -> Result<Self> {
        ensure!(
            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid running Rex release"
        );
        let binary = root.join("releases").join(&hash).join(super::PROGRAM);
        ensure!(
            usable(binary.clone(), hash).await?,
            "cannot verify running Rex binary {}",
            binary.display()
        );
        Ok(Self { binary, socket })
    }

    async fn revision(&self) -> Result<u64> {
        ensure!(
            socket_exists(&self.socket)?,
            "missing Rex control socket {}",
            self.socket.display()
        );
        let mut command = Command::new(&self.binary);
        command
            .env_clear()
            .env("HOME", self.socket.parent().unwrap())
            .args(["--autostart=false", "--server"])
            .arg(&self.socket)
            .args(["api", "call", "server.status"]);
        let output = Run::new(command)
            .timeout(Duration::from_secs(15))
            .checked()
            .await?;
        let status: Status =
            serde_json::from_slice(&output.stdout).context("invalid Rex server status")?;
        status.revision(&self.socket)
    }
}

#[derive(Deserialize)]
struct Status {
    #[serde(default)]
    api_revision: u64,
    exit_empty: bool,
    listeners: Vec<Listener>,
}

#[derive(Deserialize)]
struct Listener {
    transport: String,
    addresses: Vec<PathBuf>,
}

impl Status {
    fn revision(self, socket: &Path) -> Result<u64> {
        ensure!(
            self.exit_empty
                && matches!(&self.listeners[..], [local]
            if local.transport == "unix" && local.addresses == [socket]),
            "unexpected Rex server at {}",
            socket.display()
        );
        Ok(self.api_revision)
    }
}

fn socket_exists(socket: &Path) -> Result<bool> {
    match socket.symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        result => ensure!(
            result?.file_type().is_socket(),
            "{} is not a Rex socket",
            socket.display()
        ),
    }
    Ok(true)
}

async fn stale(socket: &Path) -> Result<bool> {
    if !socket_exists(socket)? {
        return Ok(false);
    }
    match UnixStream::connect(socket).await {
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => Ok(true),
        Err(error) => Err(error.into()),
        Ok(_) => bail!("another server is listening on {}", socket.display()),
    }
}
