//! The jobserver of each admitted command and running CI job, and the jobs
//! a command's tools took as it started, as the daemon keeps them.
use std::time::{Duration, Instant};

use shoal_daemon_base::run_usage::predicted;
use shoal_ids::queue_entry_ids::QueueEntryId;

use shoal_curves::Prediction;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::CountedAt,
    runs::{Estimate, Tokens},
};

use super::{
    AgentQueue, Measured, OneShot, OneShotAdmission, OneShotWork, oneshot_id, oneshot_number,
};
use crate::queue::concurrency::{
    Build, Controlled, JOB_SHOWS_ITS_SIZE_AFTER, Memory, PerJob, Starting, would_run_more,
};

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

/// The jobs a run's tools take as it starts, which stay until it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AtStart {
    Waiting,
    Granted { jobs: u32, at: Instant },
}

impl AtStart {
    fn granted(self) -> Option<(u32, Instant)> {
        match self {
            Self::Waiting => None,
            Self::Granted { jobs, at } => Some((jobs, at)),
        }
    }
}

impl OneShot {
    /// Paused, its clients still hold their tokens, and its tools their
    /// jobs.
    fn jobs_held(&self) -> Option<Controlled> {
        let OneShotWork::Measured(measured) = &self.work else {
            return None;
        };
        let per_job = measured.per_job?;
        let jobs = self.jobs.as_ref().filter(|jobs| jobs.runs_a_jobserver());
        let at_start = self.at_start.and_then(AtStart::granted);
        if self.admitted.borrow().is_none() || (jobs.is_none() && at_start.is_none()) {
            return None;
        }
        let now = Instant::now();
        let young_at_start = (at_start
            .filter(|(_, at)| now.duration_since(*at) < JOB_SHOWS_ITS_SIZE_AFTER))
        .map_or(0, |(jobs, _)| jobs);
        Some(Controlled {
            per_job: self.per_job_now(per_job),
            jobserver: jobs.is_some(),
            granted: jobs.map_or(0, |jobs| jobs.granted),
            reported: jobs.and_then(|jobs| jobs.reported).unwrap_or_default(),
            at_start: at_start.map_or(0, |(jobs, _)| jobs),
            young_jobs: jobs
                .map_or(0, |jobs| jobs.young_tokens(now))
                .max(young_at_start),
            using: self.using,
            ends_in: self.runs_for(),
        })
    }

    fn starting(&self) -> Option<Starting> {
        let OneShotWork::Measured(measured) = &self.work else {
            return None;
        };
        let waits = self.waits() && self.at_start == Some(AtStart::Waiting);
        waits.then_some(Starting {
            per_job: measured.per_job?,
            runs_for: self.runs_for(),
        })
    }

    /// A predicted run costs each job what its prediction says from now on,
    /// where that is less than its key's runs say of any job, with the
    /// prediction's margin.
    fn per_job_now(&self, per_job: PerJob) -> PerJob {
        match self.prediction() {
            Some(prediction) => per_job.predicted(&prediction),
            None => per_job,
        }
    }

    pub(super) fn controlled(&self) -> Option<Controlled> {
        self.jobs_held().filter(|_| !self.pause_state.paused())
    }

    /// A command waiting for a jobserver or for its jobs at start counts at
    /// one job. A running one with neither known counts at what its
    /// prediction says, else at its whole estimate.
    fn basis(&self) -> Option<(&Measured, Basis)> {
        let OneShotWork::Measured(measured) = &self.work else {
            return None;
        };
        if let Some(held) = self.jobs_held() {
            return Some((measured, Basis::Jobs(held)));
        }
        let basis = match (measured.per_job, measured.estimate, self.prediction()) {
            (Some(per_job), ..) if self.waits() => Basis::OneJob(per_job),
            (_, Some(estimate), Some(prediction)) => Basis::Prediction(estimate, prediction),
            _ => Basis::Estimate,
        };
        Some((measured, basis))
    }

    /// The bytes it is expected to use, as its [`Basis`] counts them.
    pub(super) fn expected(&self) -> Option<u64> {
        let (measured, basis) = self.basis()?;
        match basis {
            Basis::Jobs(held) => Some(held.expected()),
            Basis::OneJob(per_job) => Some(per_job.expected(1, 0, 0)),
            Basis::Prediction(estimate, prediction) => {
                Some(predicted(&estimate, &prediction).memory)
            }
            Basis::Estimate => measured.expected(),
        }
    }

    /// What [`OneShot::expected`] counts it at.
    pub(super) fn counted_at(&self) -> CountedAt {
        let Some((measured, basis)) = self.basis() else {
            return CountedAt::AgentStart;
        };
        match basis {
            Basis::Jobs(held) => CountedAt::Jobs { jobs: held.jobs() },
            Basis::OneJob(_) => CountedAt::Jobs { jobs: 1 },
            Basis::Prediction(_, prediction) => CountedAt::Prediction {
                runs: u32::try_from(prediction.neighbours).unwrap_or(u32::MAX),
            },
            Basis::Estimate if measured.estimate.is_some() => CountedAt::Estimate,
            Basis::Estimate => CountedAt::AgentStart,
        }
    }

    /// What [`OneShot::expected`] adds for how far its predictions miss.
    pub(super) fn margin(&self) -> u64 {
        let Some((measured, basis)) = self.basis() else {
            return 0;
        };
        match basis {
            Basis::Jobs(held) => held.margin(),
            Basis::OneJob(per_job) => per_job.margin(1),
            Basis::Prediction(estimate, prediction) => predicted(&estimate, &prediction).margin,
            Basis::Estimate => measured.margin(),
        }
    }
}

/// What admission counts a running command by.
enum Basis {
    /// The jobs its clients and tools hold.
    Jobs(Controlled),
    /// One job, while it waits for its jobserver or its jobs at start.
    OneJob(PerJob),
    /// What its prediction from earlier runs says.
    Prediction(Estimate, Prediction),
    /// Its whole estimate, where it has one.
    Estimate,
}

/// A running CI job, as its runner counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobRun {
    pub per_job: PerJob,
    /// What its workspace holds now.
    pub using: u64,
    pub ends_in: Option<Duration>,
}

impl AgentQueue {
    pub fn controlled_runs(&self) -> Vec<(Build, Controlled)> {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.iter())
            .filter_map(|(number, run)| Some((Build::Run(oneshot_id(*number)), run.controlled()?)))
            .collect()
    }

    pub fn starting_runs(&self) -> Vec<(QueueEntryId, Starting)> {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.iter())
            .filter_map(|(number, run)| Some((oneshot_id(*number), run.starting()?)))
            .collect()
    }

    pub fn grant_at_start(&self, grants: &[(QueueEntryId, u32)]) {
        let now = Instant::now();
        let mut oneshots = self.oneshots.lock().unwrap();
        for (id, jobs) in grants {
            let run = oneshot_number(id).and_then(|number| oneshots.runs.get_mut(&number));
            if let Some(run) = run {
                run.at_start = Some(AtStart::Granted {
                    jobs: *jobs,
                    at: now,
                });
            }
        }
    }

    pub fn controls_jobs(&self) -> bool {
        let oneshots = self.oneshots.lock().unwrap();
        let commands = (oneshots.runs.values())
            .any(|run| run.jobs.is_some() && run.admitted.borrow().is_some());
        commands || !self.job_jobservers.lock().unwrap().is_empty()
    }

    pub fn grant_jobs(&self, grants: &[(Build, u32)]) {
        let now = Instant::now();
        let mut oneshots = self.oneshots.lock().unwrap();
        let mut jobs = self.job_jobservers.lock().unwrap();
        for (build, tokens) in grants {
            let granted = match build {
                Build::Run(id) => oneshot_number(id)
                    .and_then(|number| oneshots.runs.get_mut(&number))
                    .and_then(|run| run.jobs.as_mut()),
                Build::Job(space) => jobs.get_mut(space),
            };
            if let Some(granted) = granted {
                granted.grant(*tokens, now);
            }
        }
    }

    /// The CI job in `space` runs under a jobserver whose grants
    /// `send_grant` sends its wrapper, until [`Self::job_ended`].
    pub fn run_job(
        &self,
        space: &SpaceId,
        known: JobserverKnown,
        send_grant: impl Fn(u32) + Send + Sync + 'static,
    ) {
        let jobs = RunJobs::new(Box::new(send_grant), known);
        self.job_jobservers
            .lock()
            .unwrap()
            .insert(space.clone(), jobs);
    }

    /// Returns whether the CI job in `space` newly would run more jobs.
    pub fn job_tokens(&self, space: &SpaceId, tokens: Tokens) -> bool {
        let mut jobs = self.job_jobservers.lock().unwrap();
        (jobs.get_mut(space)).is_some_and(|jobs| jobs.report(tokens, Instant::now()))
    }

    pub fn job_ended(&self, space: &SpaceId) {
        self.job_jobservers.lock().unwrap().remove(space);
    }

    /// The CI job `run` in `space`, as the control law counts it, where
    /// it runs under a jobserver.
    pub fn controlled_job(&self, space: &SpaceId, run: JobRun) -> Option<Controlled> {
        let jobs = self.job_jobservers.lock().unwrap();
        let jobs = jobs.get(space).filter(|jobs| jobs.runs_a_jobserver())?;
        Some(Controlled {
            per_job: run.per_job,
            jobserver: true,
            granted: jobs.granted,
            reported: jobs.reported.unwrap_or_default(),
            at_start: 0,
            young_jobs: jobs.young_tokens(Instant::now()),
            using: run.using,
            ends_in: run.ends_in,
        })
    }

    /// The tokens of the CI job in `space`, as its wrapper last reported
    /// them.
    pub fn job_reported_tokens(&self, space: &SpaceId) -> Option<Tokens> {
        let jobs = self.job_jobservers.lock().unwrap();
        jobs.get(space)?.reported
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

    /// Its tools take the jobs admission grants it as it starts, or run
    /// those an earlier daemon granted, `started_with`, which count as
    /// young since this daemon knows none of their ages.
    pub fn takes_concurrency(&self, started_with: Option<u32>) {
        let at_start = match started_with {
            Some(jobs) => AtStart::Granted {
                jobs,
                at: Instant::now(),
            },
            None => AtStart::Waiting,
        };
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.at_start = Some(at_start);
        }
    }

    /// None where admission granted it nothing, as when it started at once.
    pub fn jobs_at_start(&self) -> Option<u32> {
        let oneshots = self.queue.oneshots.lock().unwrap();
        let run = oneshots.runs.get(&self.number)?;
        run.at_start
            .and_then(AtStart::granted)
            .map(|(jobs, _)| jobs)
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
