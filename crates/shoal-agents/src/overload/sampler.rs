//! The overload monitor's sampling thread. It reads the machine and decides
//! on an OS thread of its own, so a stalled async runtime delays neither, and
//! hands warnings and stops to the async side without waiting on them.
use std::{
    sync::{Arc, mpsc as std_mpsc},
    thread::JoinHandle,
    time::Duration,
};
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};

use super::{
    Monitor, Pressure, Recovery, pressure_log::PressureLog, protection_changed, publish_busy_cpu,
};
use crate::{
    Agents,
    config::{Config, MachineLimit},
    daemon::Daemon,
    log,
    outside_memory::{Origin, Series},
    process::load::{self, MemoryReading},
    time::UnixTime,
    warnings::{Signal, Warning},
};

/// One sample's warnings, with when it was taken.
pub(super) type Warned = (Instant, Vec<(Signal, Warning)>);

/// The async side's ends of the handoff from the sampling thread.
pub(super) struct Handoff {
    pub(super) warnings: mpsc::Receiver<Warned>,
    /// The pressure to stop work for, one stop at a time.
    pub(super) stops: mpsc::Receiver<Pressure>,
    /// The pressure the latest sample found, which a stop handed over
    /// earlier must still find before it stops anything.
    pub(super) pressing: watch::Receiver<Option<Pressing>>,
    /// Whether each stop stopped anything.
    pub(super) outcomes: std_mpsc::Sender<bool>,
    /// The origins of memory outside Shoal whose horizon a sample ended.
    pub(super) origins: mpsc::Receiver<Vec<Origin>>,
}

/// Pressure a sample found, with the config it measured it under.
#[derive(Clone)]
pub(super) struct Pressing {
    pub(super) pressure: Pressure,
    pub(super) config: Arc<Config>,
}

/// Start the sampling thread on the machine's clock.
pub(super) fn spawn(
    agents: Arc<Agents>,
    daemon: Arc<dyn Daemon>,
) -> std::io::Result<(JoinHandle<()>, Handoff)> {
    let (sampler, handoff) = Sampler::new(agents, daemon);
    let thread = std::thread::Builder::new()
        .name("overload monitor".to_owned())
        .spawn(move || sampler.run(MachineClock))?;
    Ok((thread, handoff))
}

/// The time the sampling thread reads and waits on.
pub(super) trait Clock {
    fn now(&self) -> Instant;
    fn sleep(&mut self, duration: Duration);
}

struct MachineClock;

impl Clock for MachineClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

pub(super) struct Sampler {
    agents: Arc<Agents>,
    daemon: Arc<dyn Daemon>,
    /// The config the monitor's windows were observed under.
    config: Arc<Config>,
    monitor: Monitor,
    pressure_log: PressureLog,
    /// The previous sample's count of pages swapped in, with when it was
    /// taken, which this sample's rate counts from.
    swap_ins: Option<(Instant, u64)>,
    /// Memory outside Shoal's work over the recent samples.
    outside: Series,
    warnings: mpsc::Sender<Warned>,
    stops: mpsc::Sender<Pressure>,
    pressing: watch::Sender<Option<Pressing>>,
    outcomes: std_mpsc::Receiver<bool>,
    origins: mpsc::Sender<Vec<Origin>>,
    /// A stop handed over awaits its outcome, so no other is handed over.
    stopping: bool,
}

impl Sampler {
    pub(super) fn new(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) -> (Self, Handoff) {
        // One sample's warnings at a time: the async side warns each space
        // at most once per repeat interval, so one it has no room for loses
        // nothing a later sample does not bring.
        let (warnings, warnings_out) = mpsc::channel(1);
        let (stops, stops_out) = mpsc::channel(1);
        let (pressing, pressing_out) = watch::channel(None);
        let (outcomes_in, outcomes) = std_mpsc::channel();
        // Origins end minutes apart, so a few cover any write the async
        // side has yet to finish.
        let (origins, origins_out) = mpsc::channel(16);
        let sampler = Self {
            config: agents.config.current(),
            agents,
            daemon,
            monitor: Monitor::default(),
            pressure_log: PressureLog::default(),
            swap_ins: None,
            outside: Series::default(),
            warnings,
            stops,
            pressing,
            outcomes,
            origins,
            stopping: false,
        };
        let handoff = Handoff {
            warnings: warnings_out,
            stops: stops_out,
            pressing: pressing_out,
            outcomes: outcomes_in,
            origins: origins_out,
        };
        (sampler, handoff)
    }

    /// Sample each poll interval on `clock` until the async side has gone.
    /// Recovery is published with every protection off too: an agent
    /// stopped before they were disabled still waits for it.
    pub(super) fn run(mut self, mut clock: impl Clock) {
        let mut wait = Duration::from_secs(self.config.machine.overload.poll_seconds);
        loop {
            clock.sleep(wait);
            let Some(next) = self.sample(clock.now()) else {
                return;
            };
            wait = next;
        }
    }

    /// Take one sample at `now` and act on it, returning how long to wait
    /// for the next; `None` once the async side has gone.
    pub(super) fn sample(&mut self, now: Instant) -> Option<Duration> {
        if self.stops.is_closed() {
            return None;
        }
        if self.stopped() {
            self.pressing.send_replace(None);
            let cooldown = self.config.machine.overload.cooldown_seconds;
            return Some(Duration::from_secs(cooldown));
        }
        // Check after sleeping, so a reload during it cannot be sampled
        // under the old thresholds. Publication already withdrew readiness,
        // and earlier readings do not count toward the new thresholds.
        let current = self.agents.config.current();
        let changed = protection_changed(&self.config, &current);
        self.config = current;
        if changed {
            self.monitor = Monitor::default();
            self.pressing.send_replace(None);
        } else {
            let readings = Readings::take(&self.config, &self.agents, &*self.daemon);
            self.decide(now, readings);
        }
        Some(Duration::from_secs(
            self.config.machine.overload.poll_seconds,
        ))
    }

    /// Whether a stop handed over has since stopped work, which restarts
    /// every window.
    fn stopped(&mut self) -> bool {
        let Ok(stopped) = self.outcomes.try_recv() else {
            return false;
        };
        self.stopping = false;
        if stopped {
            self.monitor = Monitor::default();
        }
        stopped
    }

    /// Act on `readings` taken at `now`: publish what admission and
    /// recovery read, and hand over this sample's warnings and a stop.
    pub(super) fn decide(&mut self, now: Instant, readings: Readings) {
        let config = self.config.clone();
        let settings = &config.machine.overload;
        let swap_in = self.swap_in_rate(now, readings.memory.as_ref());
        if let Some(reading) = &readings.memory {
            self.pressure_log.observe(now, reading, swap_in);
        }
        self.follow_outside(readings.at, readings.memory.as_ref());
        let memory = readings.memory.map(|reading| reading.pressure);
        let admission = admission(&config);
        publish_busy_cpu(&self.agents, now, settings, admission, &readings.cpu);
        self.monitor.observe(now, settings, readings.cpu);
        let pressure = self.monitor.reason(now, settings, memory);
        self.publish_recovery(now, settings, memory, readings.disk_safe);
        let warnings = self
            .monitor
            .warnings(now, settings, memory, readings.limited);
        self.hand_over(now, warnings, pressure);
    }

    /// The pages swapped in per second since the previous sample, from
    /// `reading`'s count taken at `now`, which the next sample counts from.
    fn swap_in_rate(&mut self, now: Instant, reading: Option<&MemoryReading>) -> Option<f64> {
        let current = reading.and_then(|reading| reading.swap_ins);
        let previous = std::mem::replace(&mut self.swap_ins, current.map(|count| (now, count)));
        let ((at, previous), current) = (previous?, current?);
        load::swap_in_rate(previous, current, now.saturating_duration_since(at))
    }

    /// Follow memory outside Shoal's work as `reading`, taken at `at`, reads
    /// it, and hand over the origins whose horizon it ended.
    fn follow_outside(&mut self, at: UnixTime, reading: Option<&MemoryReading>) {
        let outside = reading.and_then(MemoryReading::outside_work);
        let gap = super::sample_gap(&self.config.machine.overload);
        let ended = self.outside.observe(at, outside, gap);
        if !ended.is_empty() {
            let _ = self.origins.try_send(ended);
        }
    }

    /// Advance the healthy window on this sample's readings and publish it.
    fn publish_recovery(
        &mut self,
        now: Instant,
        settings: &crate::config::overload::Overload,
        memory: Option<load::MemoryPressure>,
        disk_safe: bool,
    ) {
        let recovery = &self.agents.overload_recovery;
        let epoch = recovery.epoch();
        match self
            .monitor
            .recovery(now, settings, epoch, memory, disk_safe)
        {
            Recovery::Revoke => recovery.reset(),
            Recovery::Publish(ready) => recovery.publish(ready),
        }
    }

    /// Hand the async side this sample's `warnings` and `pressure`, and a
    /// stop for it unless one awaits its outcome.
    fn hand_over(
        &mut self,
        now: Instant,
        warnings: Vec<(Signal, Warning)>,
        pressure: Option<Pressure>,
    ) {
        if !warnings.is_empty() {
            let _ = self.warnings.try_send((now, warnings));
        }
        self.pressing
            .send_replace(pressure.map(|pressure| Pressing {
                pressure,
                config: self.config.clone(),
            }));
        if let Some(pressure) = pressure
            && !self.stopping
        {
            self.stopping = self.stops.try_send(pressure).is_ok();
        }
    }
}

/// Whether job admission reads CPU ticks under `config`.
fn admission(config: &Config) -> bool {
    config.machine.max_jobs == MachineLimit::Dynamic
}

/// One sample's machine readings. A disabled protection reads as calm.
pub(super) struct Readings {
    /// When they were taken.
    pub(super) at: UnixTime,
    /// `None` with memory protection off or a failed reading.
    pub(super) memory: Option<MemoryReading>,
    /// `memory` counts Shoal's work against its memory limit.
    pub(super) limited: bool,
    pub(super) cpu: anyhow::Result<load::CpuTicks>,
    pub(super) disk_safe: bool,
}

impl Readings {
    /// Take one sample, reading CPU ticks for CPU warnings or dynamic job
    /// admission.
    fn take(config: &Config, agents: &Agents, daemon: &dyn Daemon) -> Self {
        let settings = &config.machine.overload;
        let work = daemon.memory().work_limit();
        Self {
            at: UnixTime::now(),
            memory: memory_reading(settings, work, agents.agent_queue.paused_swap()),
            limited: work.is_some(),
            cpu: if settings.cpu.enabled || admission(config) {
                load::cpu_ticks()
            } else {
                Ok(load::CpuTicks::default())
            },
            disk_safe: agents.config.disk_space_recovered(),
        }
    }
}

/// This sample's memory reading against the configured levels, the
/// machine's with that of Shoal's work against its `work` limit, the work's
/// with the swap on disk that paused commands hold, `set_aside`, unused;
/// `None` with memory protection off or a failed reading, which is logged.
fn memory_reading(
    settings: &crate::config::overload::Overload,
    work: Option<load::WorkLimit>,
    set_aside: u64,
) -> Option<MemoryReading> {
    if !settings.memory.enabled {
        return None;
    }
    load::memory(&settings.memory_levels(), work, set_aside)
        .inspect_err(|error| log!("memory overload monitor: {error:#}"))
        .ok()
}

#[cfg(test)]
mod tests;
