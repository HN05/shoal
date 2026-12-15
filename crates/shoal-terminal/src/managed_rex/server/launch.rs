use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    process::Stdio,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use backon::{ExponentialBuilder, Retryable};
use shoal_core::workers::detached_command;
use tokio::process::Child;

use super::{Endpoint, Environment, stale};

pub(super) struct Planned<'a> {
    endpoint: &'a Endpoint,
    lock: File,
    stale: bool,
}

impl<'a> Planned<'a> {
    pub(super) async fn new(endpoint: &'a Endpoint, lock: File) -> Result<Self> {
        Ok(Self {
            endpoint,
            lock,
            stale: stale(&endpoint.socket).await?,
        })
    }

    pub(super) async fn start(self, root: &Path, env: &Environment) -> Result<u64> {
        let endpoint = self.endpoint;
        let log = root.join("server.log");
        let mut child = self.spawn(root, &log, env)?;
        tokio::select! {
            result = ready(endpoint) => result,
            status = child.wait() => bail!("Rex exited during startup ({}): {}", status?, diagnostic(&log)),
        }
    }

    fn spawn(mut self, root: &Path, log: &Path, env: &Environment) -> Result<Child> {
        let Endpoint { binary, socket } = self.endpoint;
        if self.stale {
            fs::remove_file(socket)?;
        }
        let config = root.join("init.lua");
        File::options().append(true).create(true).open(&config)?;
        let release = binary
            .parent()
            .and_then(Path::file_name)
            .context("missing Rex release")?;
        self.lock.set_len(0)?;
        self.lock.write_all(release.as_encoded_bytes())?;

        let mut command = detached_command(&[binary.as_os_str().to_owned()]);
        command
            .env_clear()
            .envs(server_environment(env))
            .env("REX_SERVER", socket)
            .env("REX_BIN_DIR", binary.parent().unwrap())
            .current_dir(root)
            .args([
                "server",
                "run",
                "--exit-empty",
                "--max-windows",
                "0",
                "--socket-mode",
                "0600",
                "--listen",
            ])
            .arg(socket)
            .arg("--state-dir")
            .arg(root.join("state"))
            .arg("--config")
            .arg(config)
            .args(["--log-level", "warn", "--log-max-size", "5MiB"])
            // Rex keeps stdin open for its lifetime. A launcher crash cannot release its lock.
            .stdin(self.lock)
            .stdout(Stdio::null())
            .stderr(File::create(log)?)
            .spawn()
            .with_context(|| format!("start Rex server {}", binary.display()))
    }
}

fn server_environment(env: &Environment) -> impl Iterator<Item = (String, String)> {
    let terminals: Vec<_> = crate::hosts()
        .flat_map(|host| crate::place_variable_names(host.name()))
        .collect();
    crate::env::without_secrets(env)
        .into_iter()
        .filter(move |(name, _)| {
            !name.starts_with(crate::env::PREFIX)
                && !name.starts_with("REX_")
                && !terminals.contains(&name.as_str())
        })
}

fn startup_delays() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_millis(25))
        .with_max_delay(Duration::from_secs(1))
        .with_max_times(35)
}

async fn ready(endpoint: &Endpoint) -> Result<u64> {
    let check = || endpoint.revision();
    tokio::time::timeout(Duration::from_secs(30), check.retry(startup_delays()))
        .await
        .context("timed out waiting for Rex to start. Check rex/server.log and retry")?
}

fn diagnostic(log: &Path) -> String {
    let mut bytes = Vec::new();
    let _ = File::open(log).and_then(|file| file.take(8192).read_to_end(&mut bytes));
    shoal_subprocess::diagnostic(&bytes)
}
