//! A CI job's jobserver as its wrapper follows it. The daemon reads a job's
//! memory from the runner's usage samples, not from the wrapper, so the
//! wrapper follows the jobserver on a timer of its own.
use std::time::Duration;

use shoal_protocol::runs::Tokens;
use tokio::{sync::watch, time::Interval};

use super::{jobs::Jobs, mode::Mode};

const FOLLOW_EVERY: Duration = Duration::from_secs(1);

pub(super) struct JobTokens<'a> {
    jobs: &'a Jobs,
    read: watch::Receiver<Tokens>,
    follow: Interval,
}

impl<'a> JobTokens<'a> {
    /// The jobserver of the CI job `mode` runs, whose first
    /// [`Self::changed`] reports its tokens as they are.
    pub(super) fn of(mode: &'a Mode) -> Option<Self> {
        let jobs = mode.job_jobserver()?;
        let mut read = jobs.tokens();
        read.mark_changed();
        let mut follow = tokio::time::interval(FOLLOW_EVERY);
        follow.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        Some(Self { jobs, read, follow })
    }

    /// The tokens once they change, as the wrapper's grants and its clients'
    /// jobs move them.
    pub(super) async fn changed(&mut self) -> Tokens {
        loop {
            tokio::select! {
                _ = self.follow.tick() => {
                    self.jobs.follow_jobs();
                }
                Ok(()) = self.read.changed() => return *self.read.borrow_and_update(),
            }
        }
    }

    pub(super) fn grant(&self, tokens: u32) {
        self.jobs.grant(tokens);
    }

    /// Report the tokens again, as to a daemon that reattached the job.
    pub(super) fn report_again(&mut self) {
        self.read.mark_changed();
    }
}

/// The next tokens of `tokens`, never without a jobserver.
pub(super) async fn next(tokens: &mut Option<JobTokens<'_>>) -> Tokens {
    match tokens {
        Some(tokens) => tokens.changed().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
