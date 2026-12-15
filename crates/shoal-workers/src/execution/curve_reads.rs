//! The curve of a command's memory, CPU, concurrency and programs, which its
//! watch builds from its reads each second.
use std::time::Duration;

use shoal_curves::{CpuCounter, Curve, Programs, READ_STEP, Reading, Recording};
use shoal_protocol::protocol::ScopeMemory;
use tokio::sync::watch;

use super::jobs::Concurrent;

/// What the reads of a command's run recorded.
#[derive(Debug, Default)]
pub(super) struct Measured {
    /// Its peak and kills, where it ran in a scope of its own or its tree
    /// was read.
    pub(super) memory: Option<ScopeMemory>,
    pub(super) curve: Curve,
}

/// The reads of a command's memory, CPU, concurrency and programs, kept as
/// its curve.
pub(super) struct CurveReads {
    recording: Recording,
    cpu: CpuCounter,
    concurrent: Concurrent,
    /// Where each read reports the CPU time the command used.
    cpu_time: Option<watch::Sender<Option<Duration>>>,
}

impl Default for CurveReads {
    fn default() -> Self {
        Self::following(Concurrent::default(), None)
    }
}

impl CurveReads {
    pub(super) fn following(
        concurrent: Concurrent,
        cpu_time: Option<watch::Sender<Option<Duration>>>,
    ) -> Self {
        Self {
            recording: Recording::new(READ_STEP),
            cpu: CpuCounter::default(),
            concurrent,
            cpu_time,
        }
    }

    /// Add a read `at` after the command started, which found it holding
    /// `memory`, running `programs` and, where its CPU time reads, having
    /// used `cpu_time` since it started.
    pub(super) fn read(
        &mut self,
        at: Duration,
        memory: u64,
        cpu_time: Option<Duration>,
        programs: Programs,
    ) {
        if let (Some(total), Some(reported)) = (cpu_time, &self.cpu_time) {
            reported.send_replace(Some(total));
        }
        let cpu = cpu_time.and_then(|total| self.cpu.used(at, total));
        let reading = Reading {
            at,
            memory,
            cpu,
            concurrency: self.concurrent.jobs(),
            programs,
        };
        self.recording.record(reading);
    }

    /// Count nothing over the time until `at` after the command started,
    /// while it is paused, nor of the CPU time up to `cpu_time` where that
    /// reads: what it used between its previous read and its pause.
    pub(super) fn skip(&mut self, at: Duration, cpu_time: Option<Duration>) {
        if let Some(total) = cpu_time {
            self.cpu.skip(at, total);
        }
        self.recording.skip(at);
    }

    /// The curve the reads so far make.
    pub(super) fn curve(&self) -> Curve {
        self.recording.curve()
    }
}
