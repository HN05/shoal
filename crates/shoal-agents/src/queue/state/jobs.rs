//! The jobserver of each admitted command, as the daemon keeps it.
use std::time::Instant;

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::runs::Tokens;

use super::{AgentQueue, OneShot, OneShotAdmission, OneShotWork, oneshot_id, oneshot_number};
use crate::queue::concurrency::{Controlled, JOB_SHOWS_ITS_SIZE_AFTER, Memory, would_run_more};

type SendGrant = Box<dyn Fn(u32) + Send + Sync>;

/// Whether the daemon knows that the command's wrapper runs a jobserver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobserverKnown {
    /// The daemon's admission told the wrapper to make one.
    Offered,
    /// A restarted daemon learns it only from the wrapper's report.
    OnceReported,
}

pub(super) struct RunJobs {
    granted: u32,
    granted_at: Vec<Instant>,
    reported: Option<Tokens>,
    known: JobserverKnown,
    send_grant: SendGrant,
}

impl RunJobs {
    fn new(send_grant: SendGrant, known: JobserverKnown) -> Self {
        Self {
            granted: 0,
            granted_at: Vec::new(),
            reported: None,
            known,
            send_grant,
        }
    }

    fn runs_a_jobserver(&self) -> bool {
        self.known == JobserverKnown::Offered || self.reported.is_some()
    }

    fn young_tokens(&self, now: Instant) -> u32 {
        let young = (self.granted_at.iter())
            .filter(|at| now.duration_since(**at) < JOB_SHOWS_ITS_SIZE_AFTER);
        u32::try_from(young.count()).unwrap_or(u32::MAX)
    }

    fn grant(&mut self, tokens: u32, now: Instant) {
        self.granted = tokens;
        self.age_tokens_in_use(now);
        (self.send_grant)(tokens);
    }

    /// Returns whether the command newly would run more jobs. A restarted
    /// daemon takes up the grant of an earlier one from the first report,
    /// so it takes no token back for it, and counts every token in use as
    /// young, since it knows none of their ages.
    fn report(&mut self, tokens: Tokens, now: Instant) -> bool {
        if self.reported.is_none() && self.known == JobserverKnown::OnceReported {
            self.granted = tokens.granted;
        }
        let wanted = (self.reported).is_some_and(|before| would_run_more(before, self.granted));
        self.reported = Some(tokens);
        self.age_tokens_in_use(now);
        would_run_more(tokens, self.granted) && !wanted
    }

    /// Tokens beyond a cut grant keep their ages until they come back. Of
    /// the tokens in use, those that go first are the oldest, so the young
    /// ones keep warming up.
    fn age_tokens_in_use(&mut self, now: Instant) {
        let circulating = self.reported.map_or(0, |tokens| tokens.circulating);
        let in_use = self.granted.max(circulating) as usize;
        let gone = self.granted_at.len().saturating_sub(in_use);
        self.granted_at.drain(..gone);
        let added = in_use - self.granted_at.len();
        self.granted_at.extend(std::iter::repeat_n(now, added));
    }
}

impl OneShot {
    /// Paused, its clients still hold their tokens.
    fn jobs_held(&self) -> Option<Controlled> {
        let OneShotWork::Measured(measured) = &self.work else {
            return None;
        };
        let (per_job, jobs) = (measured.per_job?, self.jobs.as_ref()?);
        let running = self.admitted.borrow().is_some() && jobs.runs_a_jobserver();
        running.then(|| Controlled {
            per_job,
            granted: jobs.granted,
            reported: jobs.reported.unwrap_or_default(),
            young_tokens: jobs.young_tokens(Instant::now()),
            using: self.using,
            ends_in: self.runs_for(),
        })
    }

    pub(super) fn controlled(&self) -> Option<Controlled> {
        self.jobs_held().filter(|_| !self.pause_state.paused())
    }

    /// A command waiting for a jobserver counts at one job. A running one
    /// without a known jobserver counts at its whole estimate.
    pub(super) fn expected(&self) -> Option<u64> {
        let OneShotWork::Measured(measured) = &self.work else {
            return None;
        };
        if let Some(held) = self.jobs_held() {
            return Some(held.expected());
        }
        match measured.per_job {
            Some(per_job) if self.waits() => Some(per_job.expected(1, 0, 0)),
            _ => measured.expected(),
        }
    }
}

impl AgentQueue {
    pub fn controlled_runs(&self) -> Vec<(QueueEntryId, Controlled)> {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.iter())
            .filter_map(|(number, run)| Some((oneshot_id(*number), run.controlled()?)))
            .collect()
    }

    pub fn controls_jobs(&self) -> bool {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.values()).any(|run| run.jobs.is_some() && run.admitted.borrow().is_some())
    }

    pub fn grant_jobs(&self, grants: &[(QueueEntryId, u32)]) {
        let now = Instant::now();
        let mut oneshots = self.oneshots.lock().unwrap();
        for (id, tokens) in grants {
            let run = oneshot_number(id).and_then(|number| oneshots.runs.get_mut(&number));
            if let Some(jobs) = run.and_then(|run| run.jobs.as_mut()) {
                jobs.grant(*tokens, now);
            }
        }
    }

    /// A warning begins at the first pass past it.
    pub fn memory_reading(&self, healthy: bool) -> Memory {
        use std::sync::atomic::Ordering;
        let warned = self.warned.swap(!healthy, Ordering::Relaxed);
        match healthy {
            true => Memory::Healthy,
            false => Memory::Warning { began: !warned },
        }
    }
}

impl OneShotAdmission<'_> {
    pub fn grants_with(
        &self,
        known: JobserverKnown,
        send_grant: impl Fn(u32) + Send + Sync + 'static,
    ) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.jobs = Some(RunJobs::new(Box::new(send_grant), known));
        }
    }

    /// Returns whether the command newly would run more jobs.
    pub fn tokens(&self, tokens: Tokens) -> bool {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        let jobs = (oneshots.runs.get_mut(&self.number)).and_then(|run| run.jobs.as_mut());
        jobs.is_some_and(|jobs| jobs.report(tokens, Instant::now()))
    }
}

#[cfg(test)]
mod tests;
