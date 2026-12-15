use std::{ffi::OsString, fs::File, path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context, Result};
use shoal_core::{process::oom, service::work::launch};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
};

pub(super) struct Scope {
    pub(super) path: PathBuf,
    _keeper: Child,
    kill: File,
}

impl Scope {
    pub(super) async fn for_step(
        command: &mut Command,
        inherited: &shoal_core::env::Environment,
    ) -> Result<Option<Self>> {
        let launcher = launch::launcher(shoal_protocol::executions::Tier::Work, inherited).await;
        Self::prepare(command, launcher)
            .await
            .context("prepare seed work scope")
    }

    async fn prepare(command: &mut Command, launcher: &[OsString]) -> Result<Option<Self>> {
        if launcher.is_empty() {
            return Ok(None);
        }
        let scope = tokio::time::timeout(Duration::from_secs(30), Self::start(launcher))
            .await
            .context("timed out starting the seed scope")??;
        scope.place(command)?;
        Ok(Some(scope))
    }

    // Keep the counters readable after the last compiler exits. The echo
    // confirms systemd-run has entered the scope and replaced itself.
    async fn start(launcher: &[OsString]) -> Result<Self> {
        let mut keeper = launch::launched(Command::new("/bin/cat"), launcher, None)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        keeper
            .stdin
            .as_mut()
            .context("seed scope input")?
            .write_u8(1)
            .await?;
        keeper
            .stdout
            .as_mut()
            .context("seed scope output")?
            .read_u8()
            .await?;
        let pid = keeper.id().context("seed scope exited")?;
        let path = oom::scope_of(pid)?.context("systemd did not start a separate seed scope")?;
        Ok(Self {
            kill: File::options().write(true).open(path.join("cgroup.kill"))?,
            path,
            _keeper: keeper,
        })
    }

    fn place(&self, command: &mut Command) -> Result<()> {
        let processes = File::options()
            .write(true)
            .open(self.path.join("cgroup.procs"))?;
        // SAFETY: write is async-signal-safe. Zero moves the calling child.
        unsafe {
            command.pre_exec(move || {
                rustix::io::write(&processes, b"0")?;
                Ok(())
            });
        }
        Ok(())
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        // A descendant can leave the process group with setsid.
        let _ = rustix::io::write(&self.kill, b"1");
    }
}

#[cfg(test)]
mod tests;
