use std::{ffi::OsString, fs::File, path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context, Result, ensure};
use shoal_core::{process::oom, service::work::launch};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
};

pub(super) struct Scope {
    pub(super) path: PathBuf,
    keeper: Child,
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

    async fn start(launcher: &[OsString]) -> Result<Self> {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", KEEPER]);
        let mut keeper = launch::launched(shell, launcher, None)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let pid = keeper.id().context("seed scope exited")?;
        let output = keeper.stdout.as_mut().context("seed scope output")?;
        ensure!(output.read_u8().await? == b'R', "seed scope did not start");
        let path = oom::scope_of(pid)?.context("systemd did not start a separate seed scope")?;
        let file = path.join("cgroup.kill");
        let kill = File::options().write(true).open(&file)?;
        let input = keeper.stdin.as_mut().context("seed scope input")?;
        input.write_all(file.as_os_str().as_encoded_bytes()).await?;
        input.write_all(b"\n").await?;
        ensure!(
            output.read_u8().await? == b'K',
            "seed scope cannot stop on disconnect"
        );
        Ok(Self { kill, path, keeper })
    }

    pub(super) async fn stop(mut self) -> Result<()> {
        rustix::io::write(&self.kill, b"1").context("stop seed scope")?;
        self.keeper.wait().await?;
        while populated(&self.path)? {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok(())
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

// Signal readiness after exec, then confirm the kill file is open before
// the daemon starts work. Even SIGKILL closes the daemon's pipe writer.
const KEEPER: &str = r#"
    printf R
    IFS= read -r file || exit 1
    exec 3>"$file"
    printf K
    read -r end
    printf 1 >&3
"#;

fn populated(path: &std::path::Path) -> Result<bool> {
    match std::fs::read_to_string(path.join("cgroup.events")) {
        Ok(events) => Ok(events.lines().any(|line| line == "populated 1")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).context("read seed scope membership"),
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
