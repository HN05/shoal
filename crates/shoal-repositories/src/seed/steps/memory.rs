use crate::{daemon::SeedAdmission, seed::container::StepContainer};
use anyhow::{Context, Result};
use shoal_core::process::{control_group, oom, programs::programs};
use shoal_core::{
    jobserver::Jobserver,
    process::usage::{TreeUsage, tree_usage},
};
use shoal_curves::{CpuCounter, Curve, FifoUse, READ_STEP, Reading, Recording};
use shoal_protocol::runs::Tokens;
use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::{process::ExitStatus, time::Duration};
use tokio::{sync::watch, time::Instant};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

pub(in crate::seed) struct BuildMemory<'a> {
    pub(super) admission: &'a dyn SeedAdmission,
    peak: AtomicU64,
    started: Instant,
    curve: Mutex<Recording>,
    /// A step ended other than by itself: a signal, its deadline, a cancel
    /// or protection's stop.
    cut_short: AtomicBool,
    oom_killed: AtomicBool,
    jobs: Option<SeedJobs>,
}

struct SeedJobs {
    jobserver: Jobserver,
    grants: watch::Receiver<u32>,
}

impl<'a> BuildMemory<'a> {
    /// Fails rather than build uncontrolled where the daemon counts the
    /// build's jobs.
    pub(in crate::seed) fn new(admission: &'a dyn SeedAdmission) -> Result<Self> {
        let jobs = admission.jobserver_grants().map(|grants| {
            let jobserver = Jobserver::create().context("make the seed build's jobserver")?;
            anyhow::Ok(SeedJobs { jobserver, grants })
        });
        Ok(Self::with_jobs(admission, jobs.transpose()?))
    }

    /// The runtime starts the steps' processes, which inherit no descriptor of
    /// the CLI's.
    pub(in crate::seed) fn without_jobserver(admission: &'a dyn SeedAdmission) -> Self {
        Self::with_jobs(admission, None)
    }

    fn with_jobs(admission: &'a dyn SeedAdmission, jobs: Option<SeedJobs>) -> Self {
        Self {
            admission,
            peak: AtomicU64::new(0),
            started: Instant::now(),
            curve: Mutex::new(Recording::new(READ_STEP)),
            cut_short: AtomicBool::new(false),
            oom_killed: AtomicBool::new(false),
            jobs,
        }
    }

    pub(super) fn jobserver(&self) -> Option<&Jobserver> {
        self.jobs.as_ref().map(|jobs| &jobs.jobserver)
    }

    pub(in crate::seed) fn peak(&self) -> u64 {
        self.peak.load(Ordering::Relaxed)
    }

    pub(in crate::seed) fn curve(&self) -> Curve {
        self.curve.lock().expect("curve reads do not panic").curve()
    }

    pub(in crate::seed) fn cut_short(&self) -> bool {
        self.cut_short.load(Ordering::Relaxed)
    }

    pub(in crate::seed) fn oom_killed(&self) -> bool {
        self.oom_killed.load(Ordering::Relaxed)
    }

    /// The kill may hit a process below the step, such as `rustc` under a
    /// `cargo` that then exits by itself.
    pub(super) fn step_ended(&self, status: ExitStatus, stopped: bool, oom: bool) {
        if oom && !stopped {
            self.oom_killed.store(true, Ordering::Relaxed);
        } else if stopped || status.signal().is_some() {
            self.cut_short.store(true, Ordering::Relaxed);
        }
    }

    pub(super) async fn follow(&self, probe: Probe<'_>) -> ! {
        let mut interval = tokio::time::interval(SAMPLE_INTERVAL);
        let mut cpu = self.step_counter();
        let mut grants = self.jobs.as_ref().map(|jobs| jobs.grants.clone());
        // A grant can come before the step, or before the build's first.
        if let Some(granted) = grants.as_mut().map(|grants| *grants.borrow_and_update()) {
            self.grant(granted);
        }
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    if let Some(usage) = probe.read().await {
                        self.add_read(usage, &mut cpu);
                    }
                }
                tokens = next_grant(&mut grants) => self.grant(tokens),
            }
        }
    }

    fn grant(&self, tokens: u32) {
        if let Some(jobserver) = self.jobserver()
            && let Ok(held) = jobserver.grant(tokens)
        {
            self.admission.jobserver_holds(held);
        }
    }

    /// None without a jobserver or where its fifo cannot be read.
    fn follow_jobs(&self) -> (Option<u32>, FifoUse) {
        let held = self
            .jobserver()
            .and_then(|jobserver| jobserver.follow().ok());
        if let Some(held) = held {
            self.admission.jobserver_holds(held);
        }
        let fifo = held.map_or(FifoUse::Unknown, Tokens::fifo_use);
        (held.map(Tokens::jobs), fifo)
    }

    fn step_counter(&self) -> CpuCounter {
        CpuCounter::starting(self.started.elapsed())
    }

    fn add_read(&self, sample: Sample, cpu: &mut CpuCounter) {
        let Sample {
            usage,
            swapped,
            cached,
        } = sample;
        self.peak.fetch_max(usage.memory, Ordering::Relaxed);
        self.admission.using(usage.memory, swapped, cached);
        let at = self.started.elapsed();
        let cpu = cpu.used(at, usage.cpu);
        let (concurrency, fifo) = self.follow_jobs();
        self.admission.reads(usage.memory, cpu, concurrency);
        let reading = Reading {
            at,
            memory: usage.memory,
            cpu,
            concurrency,
            programs: usage.programs,
            fifo,
        };
        (self.curve.lock().expect("curve reads do not panic")).record(reading);
    }
}

pub(super) enum Probe<'a> {
    Tree { pid: u32, scope: Option<&'a Path> },
    Container(&'a StepContainer<'a>),
}

impl<'a> Probe<'a> {
    pub(super) fn of(
        container: Option<&'a StepContainer<'a>>,
        (group, scope): (u32, Option<&'a Path>),
    ) -> Self {
        match container {
            Some(container) => Self::Container(container),
            None => Self::Tree { pid: group, scope },
        }
    }

    async fn read(&self) -> Option<Sample> {
        match self {
            Self::Tree { pid, scope } => {
                let (pid, path) = (*pid, scope.map(Path::to_owned));
                let read = tokio::task::spawn_blocking(move || sample(pid, path.as_deref()));
                read.await.ok()?.ok()
            }
            Self::Container(container) => container.usage().await.map(Into::into),
        }
    }
}

pub(super) struct Kills {
    group: Option<std::path::PathBuf>,
    before: Option<u64>,
}

impl Kills {
    pub(super) fn baseline(pid: u32, scope: Option<&Path>) -> Self {
        if let Some(path) = scope {
            return Self {
                group: Some(path.to_owned()),
                before: Some(0),
            };
        }
        let group = oom::group_of(pid).ok().flatten();
        Self {
            before: Self::read(group.as_deref()),
            group,
        }
    }

    fn read(group: Option<&Path>) -> Option<u64> {
        control_group::oom_kills(group?).ok().flatten()
    }

    pub(super) fn counts(&self) -> (Option<u64>, Option<u64>) {
        (self.before, Self::read(self.group.as_deref()))
    }

    pub(super) fn killed(&self) -> bool {
        killed_between(self.counts())
    }
}

fn killed_between((before, after): (Option<u64>, Option<u64>)) -> bool {
    matches!((before, after), (Some(before), Some(after)) if after > before)
}

struct Sample {
    usage: TreeUsage,
    swapped: u64,
    cached: u64,
}

impl From<TreeUsage> for Sample {
    fn from(usage: TreeUsage) -> Self {
        Self {
            swapped: usage.memory,
            cached: 0,
            usage,
        }
    }
}

fn sample(pid: u32, scope: Option<&Path>) -> Result<Sample> {
    if let Some(path) = scope
        && let Ok(Some(memory)) = control_group::working_set(path)
    {
        let processes = oom::scope_processes(path).unwrap_or_default();
        let resident = control_group::resident(path)?.unwrap_or(memory);
        let usage = TreeUsage {
            memory,
            resident,
            cpu: control_group::cpu_time(path)?.unwrap_or_default().total,
            programs: programs(processes),
        };
        return Ok(Sample {
            usage,
            swapped: control_group::swapped(path)?.unwrap_or_default(),
            cached: control_group::active_cache(path)?.unwrap_or_default(),
        });
    }
    tree_usage(pid).map(Into::into)
}

/// Never resolves without a jobserver.
async fn next_grant(grants: &mut Option<watch::Receiver<u32>>) -> u32 {
    let Some(grants) = grants else {
        return std::future::pending().await;
    };
    match grants.changed().await {
        Ok(()) => *grants.borrow_and_update(),
        Err(_) => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
