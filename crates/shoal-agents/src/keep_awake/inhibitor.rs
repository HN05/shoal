//! The platform's sleep inhibitor as a child process of the daemon.
use std::{process::Stdio, time::Duration};

use anyhow::{Context, Result, anyhow};
use tokio::{
    io::AsyncReadExt,
    process::{Child, ChildStderr, ChildStdin, Command},
};

use super::Lock;
use crate::log;

/// How long an ended inhibitor's remaining stderr may take to arrive.
const REMAINDER_GUARD: Duration = Duration::from_secs(1);

/// The platform's command that holds `lock` while the command it is given,
/// `cat` reading the daemon's pipe, runs. macOS holds no lid lock.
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

    pub(super) fn start(argv: &[&str]) -> Result<Self> {
        let (program, args) = argv.split_first().context("empty inhibitor command")?;
        let mut child = Command::new(program)
            .args(args)
            .arg("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("start {program}"))?;
        Ok(Self {
            program: (*program).into(),
            stderr: child.stderr.take(),
            _input: child.stdin.take(),
            child,
            said: Vec::new(),
        })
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
