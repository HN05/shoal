//! The signals that end the daemon, each with the process that sent it, so
//! the log of a daemon something else stopped names what did.
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicI32, Ordering},
    },
};

use anyhow::Result;
use tokio::signal::unix::{Signal, SignalKind, signal};

use crate::process::described;

pub(super) struct StopSignals {
    terminate: Watched,
    interrupt: Watched,
}

struct Watched {
    name: &'static str,
    received: Signal,
    /// The PID the kernel gave with the latest delivery, 0 when no process
    /// sent it, as for a terminal's Ctrl-C.
    sender: Arc<AtomicI32>,
}

pub(super) struct StopSignal {
    name: &'static str,
    sender: Option<Sender>,
}

struct Sender {
    pid: u32,
    /// The file it runs, or its name where the kernel hides the file, without
    /// its arguments, which can carry secrets.
    /// `None` when it could not be read, as once a short `kill` has exited.
    program: Option<String>,
}

impl StopSignals {
    pub(super) fn listen() -> Result<Self> {
        Ok(Self {
            terminate: Watched::listen("SIGTERM", SignalKind::terminate())?,
            interrupt: Watched::listen("SIGINT", SignalKind::interrupt())?,
        })
    }

    pub(super) async fn recv(&mut self) -> StopSignal {
        tokio::select! {
            signal = self.terminate.recv() => signal,
            signal = self.interrupt.recv() => signal,
        }
    }
}

impl Watched {
    fn listen(name: &'static str, kind: SignalKind) -> Result<Self> {
        let sender = Arc::new(AtomicI32::new(0));
        let latest = sender.clone();
        // Actions run in the order they were registered, so the sender is
        // stored before Tokio's action wakes the receiver.
        // SAFETY: the action only stores to an atomic, which is
        // async-signal-safe, and the kernel fills in the PID, or zero, for
        // both signals.
        unsafe {
            signal_hook_registry::register_sigaction(kind.as_raw_value(), move |info| {
                latest.store(info.si_pid(), Ordering::Relaxed);
            })?;
        }
        Ok(Self {
            name,
            received: signal(kind)?,
            sender,
        })
    }

    async fn recv(&mut self) -> StopSignal {
        self.received.recv().await;
        let pid = u32::try_from(self.sender.load(Ordering::Relaxed)).unwrap_or(0);
        StopSignal {
            name: self.name,
            sender: (pid > 0).then(|| Sender::look_up(pid)),
        }
    }
}

impl Sender {
    fn look_up(pid: u32) -> Self {
        Self {
            pid,
            program: described::program(pid),
        }
    }
}

impl fmt::Display for StopSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)?;
        match &self.sender {
            None => Ok(()),
            Some(Sender { pid, program: None }) => {
                write!(f, " from PID {pid}, whose program is unknown")
            }
            Some(Sender {
                pid,
                program: Some(program),
            }) => write!(f, " from PID {pid} ({program})"),
        }
    }
}

#[cfg(test)]
mod tests;
