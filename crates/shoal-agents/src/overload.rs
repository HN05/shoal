//! Stop work after sustained memory pressure, one entry of the stop order
//! at a time, then let the machine recover before evaluating another. Work
//! and leases stay owned. CPU readings only warn: `docs/design/protection.md`
//! says which resources stop work.
pub(crate) mod overruns;
mod pressure_log;
mod sampler;
pub mod stops;

pub use sampler::Pressed;

use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};

use crate::measurements::Overlapped;
use crate::process::load::{self, MemoryPressure};

use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use crate::outside_memory::{self, Origin};
use crate::time::UnixTime;
use crate::warnings::{self, Level, Signal};
use shoal_protocol::agent_ends::{EndCause, Load};
use shoal_protocol::pressure::PressureReading;

/// What a sample found the machine short of, with the reading that passed
/// its stop level. Only a hard resource, whose exhaustion fails work, is
/// one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressure {
    Memory(PressureReading),
}

impl Pressure {
    /// What protection's stops for it name.
    pub fn load(self) -> Load {
        match self {
            Self::Memory(_) => Load::Memory,
        }
    }

    /// The reading that passed its stop level.
    pub fn reading(self) -> PressureReading {
        match self {
            Self::Memory(reading) => reading,
        }
    }

    /// Why protection stops work for it.
    pub fn reason(self) -> &'static str {
        self.load().describe()
    }

    /// The cause protection's stops of agents for it record.
    pub fn cause(self) -> EndCause {
        EndCause::Pressure {
            load: self.load(),
            reading: Some(self.reading()),
        }
    }
}

#[derive(Default)]
struct Sustained {
    since: Option<Instant>,
}

impl Sustained {
    fn observe(&mut self, now: Instant, critical: bool, seconds: u64) -> bool {
        if !critical {
            self.since = None;
            return false;
        }
        now.duration_since(*self.since.get_or_insert(now)) >= Duration::from_secs(seconds)
    }
}

/// What one sample means for the published recovery.
#[derive(Debug, PartialEq)]
enum Recovery {
    /// Readings that turned unsafe revoke a restore admitted on the earlier
    /// ones before its agent starts.
    Revoke,
    /// The epoch the readings were sustained healthy in, if they were.
    Publish(Option<u64>),
}

#[derive(Default)]
struct Monitor {
    memory_stall: Sustained,
    cpu_warning: Sustained,
    /// How long each signal has stayed out of its warning range.
    memory_calm: Sustained,
    cpu_calm: Sustained,
    healthy: Sustained,
    /// Whether the last sample was safe for recovery, across window resets.
    safe: bool,
    recovery_epoch: u64,
    cpu_used: Option<f64>,
    previous_cpu: Option<load::CpuTicks>,
    last_observation: Option<Instant>,
}

impl Monitor {
    /// Take this sample's CPU reading, which [`Self::warnings`] reads, and
    /// end the windows that a late sample breaks.
    fn observe(
        &mut self,
        now: Instant,
        settings: &crate::config::overload::Overload,
        cpu: anyhow::Result<load::CpuTicks>,
    ) {
        // A late sample means the daemon was starved, which ends the windows
        // of CPU tick deltas and of health. Stall's window survives it: the
        // kernel's ten-second average stays valid however late it is read,
        // and a thrashing machine is exactly where samples come late.
        if self
            .last_observation
            .replace(now)
            .is_some_and(|previous| now.duration_since(previous) > sample_gap(settings))
        {
            self.cpu_warning = Sustained::default();
            self.memory_calm = Sustained::default();
            self.cpu_calm = Sustained::default();
            self.healthy = Sustained::default();
            self.previous_cpu = None;
        }
        let used = match cpu {
            Ok(ticks) => self
                .previous_cpu
                .replace(ticks)
                .and_then(|previous| ticks.used_percent_since(previous)),
            Err(error) => {
                log!("CPU overload monitor: {error:#}");
                self.previous_cpu = None;
                None
            }
        };
        self.cpu_used = used;
    }

    /// The pressure to stop work for, with the reading that passed its
    /// stop level: memory in use stops at once, stall only once it has
    /// held.
    fn reason(
        &mut self,
        now: Instant,
        settings: &crate::config::overload::Overload,
        memory: Option<MemoryPressure>,
    ) -> Option<Pressure> {
        let memory = memory.filter(|_| settings.memory.enabled);
        let stall = memory.and_then(|memory| memory.stalled);
        let stalled =
            (self.memory_stall).observe(now, stall.is_some(), settings.memory.sustained_seconds);
        let critical = memory.and_then(|memory| memory.critical);
        critical.or(stall.filter(|_| stalled)).map(Pressure::Memory)
    }

    /// The signals past their warning thresholds and those back below them
    /// for long enough to have cleared, after [`Self::observe`] has taken
    /// this sample's CPU reading. A signal whose warnings are off has
    /// cleared once they have been off as long; a failed reading says
    /// neither. `limited` says that `memory` counts Shoal's work against its
    /// memory limit.
    fn warnings(
        &mut self,
        now: Instant,
        settings: &crate::config::overload::Overload,
        memory: Option<MemoryPressure>,
        limited: bool,
    ) -> Vec<(Signal, Level)> {
        let memory = self.memory_level(now, settings, memory, limited);
        let cpu = self.cpu_level(now, settings);
        (memory.map(|level| (Signal::Memory, level)).into_iter())
            .chain(cpu.map(|level| (Signal::Cpu, level)))
            .collect()
    }

    fn memory_level(
        &mut self,
        now: Instant,
        settings: &crate::config::overload::Overload,
        memory: Option<MemoryPressure>,
        limited: bool,
    ) -> Option<Level> {
        let enabled = settings.warning.enabled && settings.memory.enabled;
        let calm = !enabled || memory.is_some_and(|memory| memory.safe);
        let cleared = (self.memory_calm).observe(now, calm, settings.recovery.sustained_seconds);
        if enabled && memory.is_some_and(|memory| memory.warning) {
            return Some(Level::High(warnings::memory(settings, limited)));
        }
        cleared.then_some(Level::Cleared)
    }

    fn cpu_level(
        &mut self,
        now: Instant,
        settings: &crate::config::overload::Overload,
    ) -> Option<Level> {
        let warning = &settings.warning;
        let enabled = warning.enabled && settings.cpu.enabled;
        let busy = (self.cpu_used).map(|used| used >= f64::from(warning.cpu_used_percent));
        let sustained = warning.cpu_sustained_seconds;
        let high = (self.cpu_warning).observe(now, enabled && busy == Some(true), sustained);
        let calm = !enabled || busy == Some(false);
        let cleared = (self.cpu_calm).observe(now, calm, sustained);
        if high {
            return Some(Level::High(warnings::cpu(settings)));
        }
        cleared.then_some(Level::Cleared)
    }

    /// Advance the healthy window in the current recovery `epoch`, on
    /// memory and disk alone. A new epoch restarts the window; a failed
    /// memory reading is unsafe.
    fn recovery(
        &mut self,
        now: Instant,
        settings: &crate::config::overload::Overload,
        epoch: u64,
        memory: Option<MemoryPressure>,
        disk_safe: bool,
    ) -> Recovery {
        if self.recovery_epoch != epoch {
            self.healthy = Sustained::default();
            self.recovery_epoch = epoch;
        }
        let recovery = &settings.recovery;
        let memory_safe = !settings.memory.enabled || memory.is_some_and(|memory| memory.safe);
        let disk_safe = !settings.disk.enabled || disk_safe;
        let safe = memory_safe && disk_safe;
        let was_safe = std::mem::replace(&mut self.safe, safe);
        let recovered = self.healthy.observe(now, safe, recovery.sustained_seconds);
        if was_safe && !safe {
            Recovery::Revoke
        } else {
            Recovery::Publish(recovered.then_some(epoch))
        }
    }
}

/// Protect the machine: a thread of its own samples and decides, and this
/// task stops work and warns agents as it hands over.
pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    let (thread, handoff) = sampler::spawn(agents.clone(), daemon.clone())
        .expect("start the overload monitor's thread");
    tokio::join!(
        stop_work(
            &agents,
            &*daemon,
            handoff.stops,
            handoff.pressing,
            handoff.outcomes
        ),
        warn_agents(&agents, &*daemon, handoff.warnings),
        keep_origins(&agents, handoff.origins),
        keep_overruns(&agents, handoff.overruns),
    );
    // The handoff ends only once the thread has, which it does only by
    // panicking while this task runs; the panic restarts the monitor.
    if let Ok(Err(panic)) = tokio::task::spawn_blocking(move || thread.join()).await {
        std::panic::resume_unwind(panic);
    }
}

/// Stop work for each stop the sampling thread hands over, telling it
/// whether anything stopped. A stop waits for the runtime and the operation
/// gate, so it acts on the pressure the latest sample found, and stops
/// nothing once a sample found none, or once a reload changed protection
/// since that sample.
async fn stop_work(
    agents: &Agents,
    daemon: &dyn Daemon,
    mut stops: mpsc::Receiver<Pressure>,
    pressing: watch::Receiver<Option<sampler::Pressing>>,
    outcomes: std::sync::mpsc::Sender<bool>,
) {
    while stops.recv().await.is_some() {
        let stopped = {
            let _operation = agents.gates.operation().await;
            let pressing = pressing.borrow().clone();
            match pressing {
                Some(pressing)
                    if !protection_changed(&pressing.config, &agents.config.current()) =>
                {
                    let stopping =
                        agents.stop_for_overrun(daemon, pressing.pressure, pressing.overrun);
                    agents.slow_record.pass("overload stop", stopping).await
                }
                _ => false,
            }
        };
        if outcomes.send(stopped).is_err() {
            return;
        }
    }
}

/// Tell of each signal the sampling thread finds high, and end what it
/// finds cleared.
async fn warn_agents(
    agents: &Agents,
    daemon: &dyn Daemon,
    mut warnings: mpsc::Receiver<sampler::Warned>,
) {
    while let Some(mut signals) = warnings.recv().await {
        signals.retain(|(signal, level)| match level {
            Level::High(_) => true,
            Level::Cleared => warnings::reported(agents, *signal),
        });
        if signals.is_empty() {
            continue;
        }
        let _operation = agents.gates.operation().await;
        let warning = async {
            for (signal, level) in signals {
                follow_level(agents, daemon, signal, level).await;
            }
        };
        agents.slow_record.pass("overload warnings", warning).await;
    }
}

async fn follow_level(agents: &Agents, daemon: &dyn Daemon, signal: Signal, level: Level) {
    let warning = match level {
        Level::High(warning) => warning,
        Level::Cleared => return warnings::clear(agents, signal, |_| false).await,
    };
    let warning = match signal {
        Signal::Memory => warning.holding(agents.agent_queue.held_for_memory()),
        Signal::Cpu | Signal::Disk => warning,
    };
    warnings::warn(agents, daemon, signal, &warning).await;
}

/// Keep each origin of memory outside Shoal whose horizon a sample ended,
/// which admission's margin reads.
async fn keep_origins(agents: &Agents, mut origins: mpsc::Receiver<Vec<Origin>>) {
    while let Some(ended) = origins.recv().await {
        let now = UnixTime::now();
        let kept = (agents.store)
            .write(move |tx| {
                outside_memory::record(tx, &ended, now);
                Ok(())
            })
            .await;
        if let Err(error) = kept {
            log!("memory outside Shoal: {error:#}");
        }
    }
}

/// Keep each overrun a sample ended, which a later change can learn the
/// margin from.
async fn keep_overruns(agents: &Agents, mut ended: mpsc::Receiver<overruns::OverrunRecord>) {
    while let Some(overrun) = ended.recv().await {
        let now = UnixTime::now();
        if let Some(overlap) = overrun.overlap {
            let overlap = Overlapped {
                at: now,
                hurt: overlap == overruns::OverlapSeen::Hurt,
            };
            agents
                .keep_measured(move |measured| measured.overlapped(overlap))
                .await;
        }
        let kept = (agents.store)
            .write(move |tx| {
                overruns::record(tx, &overrun, now);
                Ok(())
            })
            .await;
        if let Err(error) = kept {
            log!("memory overrun: {error:#}");
        }
    }
}

/// Whether `new` measures load against other levels than `old`: its overload
/// settings or the memory limit on Shoal's work changed.
pub fn protection_changed(old: &crate::config::Config, new: &crate::config::Config) -> bool {
    old.machine.overload != new.machine.overload
        || old.machine.work_memory_limit() != new.machine.work_memory_limit()
}

/// Give job admission this sample's CPU ticks while `admission` reads
/// them, over the CPU warning's window; a failed reading leaves it none.
pub fn publish_busy_cpu(
    agents: &Agents,
    now: Instant,
    settings: &crate::config::overload::Overload,
    admission: bool,
    cpu: &anyhow::Result<load::CpuTicks>,
) {
    agents.busy_cpu.observe(
        now,
        cpu.as_ref().ok().copied().filter(|_| admission),
        sample_gap(settings),
        Duration::from_secs(settings.warning.cpu_sustained_seconds),
    );
}

/// The longest one sample may follow another before the readings no longer
/// count as continuous.
pub fn sample_gap(settings: &crate::config::overload::Overload) -> Duration {
    Duration::from_secs(settings.poll_seconds * 3)
}

#[cfg(test)]
mod tests;
