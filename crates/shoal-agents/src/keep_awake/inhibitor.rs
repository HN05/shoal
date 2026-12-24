//! The platform's sleep inhibitor as a child process of the daemon.
use std::{process::Stdio, time::Duration};

use anyhow::{Context, Result, anyhow};
use tokio::{
    io::AsyncReadExt,
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command},
};

use super::Lock;
use crate::log;

/// How long an ended inhibitor's remaining stderr may take to arrive.
const REMAINDER_GUARD: Duration = Duration::from_secs(1);
/// How long a platform may take to grant an inhibitor its lock.
const GRANT_GUARD: Duration = Duration::from_secs(60);

/// What an inhibitor runs once the platform granted its lock: it says so on
/// stdout, then `cat` reads the daemon's pipe.
const HOLDING: &[&str] = &["sh", "-c", "echo held && exec cat"];

/// The platform's command that holds `lock` while the command it is given
/// runs, which it starts only once it holds the lock. macOS holds no lid
/// lock.
#[cfg(target_os = "macos")]
pub(super) fn platform(_: Lock) -> &'static [&'static str] {
    &["caffeinate", "-i", "-s"]
}
#[cfg(not(target_os = "macos"))]
pub(super) fn platform(lock: Lock) -> &'static [&'static str] {
    match lock {
        Lock::Lid => &[
            "systemd-inhibit",
            "--what=handle-lid-switch",
            "--who=Shoal",
            "--why=Agents' work goes to another machine first",
            "--mode=block",
        ],
        Lock::Full | Lock::None => &[
            "systemd-inhibit",
            "--what=sleep:idle:handle-lid-switch",
            "--who=Shoal",
            "--why=Agents have work",
            "--mode=block",
        ],
    }
}

/// A command that takes no lock, for a daemon on a fixed host.
pub(super) fn holding_nothing(_: Lock) -> &'static [&'static str] {
    &["env"]
}

/// A running inhibitor, which ends once dropped: its input closes and its
/// process is killed.
pub(super) struct Inhibitor {
    program: String,
    pub(super) child: Child,
    /// Drained while the inhibitor runs, so it never blocks on a full pipe.
    stderr: Option<ChildStderr>,
    /// The start of what it wrote to stderr, kept for the failure message.
    said: Vec<u8>,
    /// Closing it lets `cat`, and so the inhibitor, finish.
    _input: Option<ChildStdin>,
}

impl Inhibitor {
    /// End the inhibitor, once its process has exited, so the platform no
    /// longer counts its lock.
    pub(super) async fn end(mut self) {
        if let Err(error) = self.child.kill().await {
            log!("keep awake: could not end {}: {error}", self.program);
        }
    }

    /// Start the inhibitor `argv` names, returning once the platform granted
    /// its lock, so a lock it replaces may end then.
    pub(super) async fn start(argv: &[&str]) -> Result<Self> {
        let (program, args) = argv.split_first().context("empty inhibitor command")?;
        let mut command = Command::new(program);
        shoal_core::env::hand_down(command.as_std_mut());
        let mut child = command
            .args(args)
            .args(HOLDING)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("start {program}"))?;
        let held = child.stdout.take().context("inhibitor without stdout")?;
        let mut inhibitor = Self {
            program: (*program).into(),
            stderr: child.stderr.take(),
            _input: child.stdin.take(),
            child,
            said: Vec::new(),
        };
        match tokio::time::timeout(GRANT_GUARD, inhibitor.granted(held)).await {
            Ok(Ok(())) => Ok(inhibitor),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(anyhow!(
                "{program} was not granted its lock within {}s",
                GRANT_GUARD.as_secs()
            )),
        }
    }

    /// Wait until the inhibitor runs its command, which says so on `held`,
    /// or else for its end, with what it said.
    async fn granted(&mut self, mut held: ChildStdout) -> Result<()> {
        let mut said = [0; 1];
        let read = loop {
            let mut chunk = [0; 1024];
            tokio::select! {
                read = held.read(&mut said) => break read,
                read = read_some(&mut self.stderr, &mut chunk) => self.keep(read, &chunk),
            }
        };
        match read {
            Ok(1..) => Ok(()),
            Ok(0) | Err(_) => Err(self.ended().await),
        }
    }

    /// Wait for the inhibitor to end on its own, with what it said. Dropping
    /// the wait keeps what was read for the next one.
    pub(super) async fn ended(&mut self) -> anyhow::Error {
        let status = loop {
            let mut chunk = [0; 1024];
            tokio::select! {
                status = self.child.wait() => break status,
                read = read_some(&mut self.stderr, &mut chunk) => self.keep(read, &chunk),
            }
        };
        // `cat` shares the pipe and can outlive the inhibitor, so the rest is
        // read only while it comes promptly.
        let _ = tokio::time::timeout(REMAINDER_GUARD, self.read_remainder()).await;
        let status = match status {
            Ok(status) => status,
            Err(error) => return anyhow!(error).context(format!("wait for {}", self.program)),
        };
        match shoal_subprocess::diagnostic(&self.said).trim() {
            "" => anyhow!("{} ended ({status})", self.program),
            said => anyhow!("{} ended ({status}): {said}", self.program),
        }
    }

    async fn read_remainder(&mut self) {
        let mut chunk = [0; 1024];
        while self.stderr.is_some() {
            let read = read_some(&mut self.stderr, &mut chunk).await;
            self.keep(read, &chunk);
        }
    }

    /// Keep the start of a read from stderr, closing it at its end.
    fn keep(&mut self, read: std::io::Result<usize>, chunk: &[u8]) {
        match read {
            Ok(0) | Err(_) => self.stderr = None,
            Ok(read) => {
                let room = shoal_subprocess::MAX_DIAGNOSTIC_CHARS.saturating_sub(self.said.len());
                self.said.extend_from_slice(&chunk[..read.min(room)]);
            }
        }
    }
}

/// Read what the pipe has, or wait forever once it is closed.
async fn read_some(pipe: &mut Option<ChildStderr>, chunk: &mut [u8]) -> std::io::Result<usize> {
    match pipe {
        Some(pipe) => pipe.read(chunk).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
