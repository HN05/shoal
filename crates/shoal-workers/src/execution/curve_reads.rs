use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicU64, Ordering},
};
use std::time::Duration;

use shoal_curves::{CpuCounter, Curve, Programs, READ_STEP, Reading, Recording};
use shoal_protocol::protocol::ScopeMemory;
use tokio::sync::watch;

use super::jobs::Concurrent;

#[derive(Debug, Default)]
pub(super) struct Measured {
    /// Present where the command ran in a scope of its own or its tree was
    /// read.
    pub(super) memory: Option<ScopeMemory>,
    pub(super) curve: Curve,
}

pub(super) struct CurveReads {
    recording: Recording,
    cpu: CpuCounter,
    concurrent: Concurrent,
    reports: Option<ReadReports>,
}

#[derive(Clone)]
pub(super) struct ReadReports {
    pub(super) cpu_time: watch::Sender<Option<Duration>>,
    pub(super) peaks: Arc<ReadPeaks>,
}

/// Keeps the most of the reads, as a curve's steps do.
#[derive(Debug, Default)]
pub(super) struct ReadPeaks {
    memory: AtomicU64,
    /// Holds 0 for none.
    jobs: AtomicU32,
}

impl ReadPeaks {
    pub(super) fn note(&self, memory: u64, jobs: Option<u32>) {
        self.memory.fetch_max(memory, Ordering::Relaxed);
        self.jobs.fetch_max(jobs.unwrap_or(0), Ordering::Relaxed);
    }

    /// None for jobs where no read found any.
    pub(super) fn take(&self) -> (u64, Option<u32>) {
        let memory = self.memory.swap(0, Ordering::Relaxed);
        let jobs = self.jobs.swap(0, Ordering::Relaxed);
        (memory, Some(jobs).filter(|jobs| *jobs > 0))
    }
}

impl Default for CurveReads {
    fn default() -> Self {
        Self::following(Concurrent::default(), None)
    }
}

impl CurveReads {
    pub(super) fn following(concurrent: Concurrent, reports: Option<ReadReports>) -> Self {
        Self {
            recording: Recording::new(READ_STEP),
            cpu: CpuCounter::default(),
            concurrent,
            reports,
        }
    }

    pub(super) fn read(
        &mut self,
        at: Duration,
        memory: u64,
        cpu_time: Option<Duration>,
        programs: Programs,
    ) {
        let (concurrency, fifo) = self.concurrent.read();
        if let Some(reports) = &self.reports {
            reports.peaks.note(memory, concurrency);
            if let Some(total) = cpu_time {
                reports.cpu_time.send_replace(Some(total));
            }
        }
        let cpu = cpu_time.and_then(|total| self.cpu.used(at, total));
        let reading = Reading {
            at,
            memory,
            cpu,
            concurrency,
            programs,
            fifo,
        };
        self.recording.record(reading);
    }

    /// What it used between its previous read and its pause.
    pub(super) fn skip(&mut self, at: Duration, cpu_time: Option<Duration>) {
        if let Some(total) = cpu_time {
            self.cpu.skip(at, total);
        }
        self.recording.skip(at);
    }

    pub(super) fn curve(&self) -> Curve {
        self.recording.curve()
    }
}

#[cfg(test)]
mod tests;
