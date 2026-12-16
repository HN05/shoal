//! The jobserver of a `shoal run` command or a CI job, whose tokens the
//! daemon grants.
use std::{ffi::OsString, path::Path, sync::Arc};

use anyhow::{Context, Result};
use shoal_core::jobserver::Jobserver;
use shoal_curves::FifoUse;
use shoal_protocol::runs::Tokens;
use tokio::sync::watch;

#[derive(Clone)]
pub(super) struct Jobs {
    jobserver: Arc<Jobserver>,
    last_read: watch::Sender<Tokens>,
}

impl Jobs {
    /// Fails rather than run the command uncontrolled, which the daemon
    /// counts at one job.
    pub(super) fn create() -> Result<Self> {
        let jobserver =
            Jobserver::create().context("the daemon runs the command under a jobserver")?;
        Ok(Self::of(jobserver))
    }

    /// A CI job's, at `fifo`, which its steps name through
    /// `CARGO_MAKEFLAGS`. Fails rather than run the job uncontrolled, which
    /// the daemon counts at one job.
    pub(super) fn at(fifo: &Path) -> Result<Self> {
        let jobserver =
            Jobserver::at(fifo).context("the daemon runs the CI job under a jobserver")?;
        Ok(Self::of(jobserver))
    }

    fn of(jobserver: Jobserver) -> Self {
        Self {
            jobserver: Arc::new(jobserver),
            last_read: watch::channel(Tokens::default()).0,
        }
    }

    pub(super) fn environment(
        &self,
        command: &std::process::Command,
        inherited: impl Fn(&str) -> Option<OsString>,
    ) -> [(&'static str, OsString); 3] {
        self.jobserver.environment(command, inherited)
    }

    pub(super) fn pass_to(&self, command: &mut tokio::process::Command) {
        self.jobserver.pass_to(command.as_std_mut());
    }

    pub(super) fn grant(&self, tokens: u32) {
        self.keep(self.jobserver.grant(tokens));
    }

    pub(super) fn follow(&self) -> Tokens {
        self.keep(self.jobserver.follow())
    }

    pub(super) fn tokens(&self) -> watch::Receiver<Tokens> {
        self.last_read.subscribe()
    }

    /// An unreadable fifo keeps the last tokens read.
    fn keep(&self, read: Result<Tokens>) -> Tokens {
        let Ok(tokens) = read else {
            return *self.last_read.borrow();
        };
        self.last_read.send_if_modified(|kept| {
            let changed = *kept != tokens;
            *kept = tokens;
            changed
        });
        tokens
    }
}

/// What a run's reads record as its concurrency: the jobs its jobserver
/// runs, or those its tools took as it started where more. Its tests run
/// their threads while its build's jobserver runs one job.
#[derive(Clone, Default)]
pub(super) struct Concurrent {
    jobserver: Option<Jobs>,
    at_start: Option<u32>,
}

impl Concurrent {
    pub(super) fn new(jobserver: Option<Jobs>, at_start: Option<u32>) -> Self {
        Self {
            jobserver,
            at_start,
        }
    }

    /// The jobs it runs now, and what its jobserver's tokens show of the
    /// fifo.
    pub(super) fn read(&self) -> (Option<u32>, FifoUse) {
        let tokens = self.jobserver.as_ref().map(Jobs::follow);
        let following = tokens.map(Tokens::jobs);
        let fifo = tokens.map_or(FifoUse::Unknown, Tokens::fifo_use);
        (following.max(self.at_start), fifo)
    }
}

#[cfg(test)]
mod tests;
