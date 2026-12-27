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
    Monitor, Pressure, Recovery,
    overruns::{self, Allowance, OverlapSeen, OverrunRecord, Overruns, Sample},
    pressure_log::PressureLog,
    protection_changed, publish_busy_cpu,
};
use shoal_core::host_readings::HostReadings;
use shoal_protocol::pressure::PressureReading;
use shoal_schedule::overlap::Observer;
use shoal_schedule::overrun::{self, Margin, Overrun, Response};
use shoal_schedule::pressure::Judge;

use crate::{
    Agents,
    config::{Config, MachineLimit},
    daemon::Daemon,
    log,
    memory_pressure::{self, Sampled},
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
    /// The overruns a sample ended.
    pub(super) overruns: mpsc::Receiver<OverrunRecord>,
}

/// Pressure a sample found, with the overrun it found and the config it
/// measured it under.
#[derive(Clone)]
pub(super) struct Pressing {
    pub(super) pressure: Pressure,
    pub(super) overrun: Pressed,
    pub(super) config: Arc<Config>,
}

/// How far a sample found memory past admission's plan, the margin the
/// overrun had left, and whether full stall passed its stop level too.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pressed {
    pub over: u64,
    pub left: Margin,
    pub stalled: bool,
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
    judge: Judge,
    overlap: Observer,
    /// Memory outside Shoal's work over the recent samples.
    outside: Series,
    overruns: Overruns,
    overrun_records: mpsc::Sender<OverrunRecord>,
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
        // An overrun lasts at least a sample, so a few cover any write the
        // async side has yet to finish.
        let (overrun_records, overruns_out) = mpsc::channel(16);
        let sampler = Self {
            config: agents.config.current(),
            agents,
            daemon,
            monitor: Monitor::default(),
            pressure_log: PressureLog::default(),
            swap_ins: None,
            judge: Judge::default(),
            overlap: Observer::default(),
            outside: Series::default(),
            overruns: Overruns::default(),
            overrun_records,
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
            overruns: overruns_out,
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
        let config = &self.config;
        (self.overruns).reload(|swap_free| overruns::allowance(&config.machine, swap_free));
        if changed {
            self.monitor = Monitor::default();
            self.judge = Judge::default();
            self.overlap = Observer::default();
            self.agents.memory_judged.publish(None);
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
        let judged = memory_pressure::judge(
            &mut self.judge,
            now.into_std(),
            readings.memory.as_ref(),
            settings,
        );
        let headroom =
            memory_pressure::headroom(now.into_std(), readings.memory.as_ref(), settings);
        let runs = self.agents.agent_queue.overlapping();
        let overlap = memory_pressure::overlap_sample(&judged, readings.memory.as_ref(), runs);
        let overlap = self.overlap.observe(overlap);
        (self.agents.memory_judged).publish(Some(Sampled {
            judged,
            headroom,
            overlap,
        }));
        if let Some(reading) = &readings.memory {
            self.pressure_log
                .observe(now, reading, swap_in, judged.pressure);
        }
        let memory = (readings.memory)
            .map(|reading| memory_pressure::heeding(reading, Some(&judged), settings).pressure);
        self.follow_outside(readings.at, readings.memory.as_ref());
        let sample = (readings.memory.as_ref().zip(memory)).map(|(reading, pressure)| {
            let warning = settings.warning.memory_used_percent;
            Sample {
                overlap,
                ..Sample::of(reading, pressure, warning, settings.memory.used_percent)
            }
        });
        let native = readings
            .memory
            .is_some_and(|reading| reading.native.is_some());
        let admission = admission(&config);
        publish_busy_cpu(&self.agents, now, settings, admission, &readings.cpu);
        self.monitor.observe(now, settings, readings.cpu);
        let pressure = self.monitor.reason(now, settings, memory);
        let (pressure, overrun) = self.ride_out((now, readings.at), sample, native, pressure);
        self.publish_recovery(now, settings, memory, readings.disk_safe);
        let warnings = self
            .monitor
            .warnings(now, settings, memory, readings.limited);
        self.hand_over(now, warnings, pressure.map(|pressure| (pressure, overrun)));
    }

    /// Follow the overrun `sample`, taken at `now`, finds, and hold back
    /// `pressure`'s stop for memory in use while it rides out. Under macOS's
    /// `native` pressure the machine has no margin: it reads past its
    /// warning wherever it stops work.
    fn ride_out(
        &mut self,
        (now, at): (Instant, UnixTime),
        sample: Option<Sample>,
        native: bool,
        pressure: Option<Pressure>,
    ) -> (Option<Pressure>, Pressed) {
        let config = self.config.clone();
        let agents = self.agents.clone();
        let allowance = || match native {
            true => (0, Allowance::NONE),
            false => {
                let swap_free = overrun_swap_free(&agents.host);
                (swap_free, overruns::allowance(&config.machine, swap_free))
            }
        };
        let rides = |left: Margin, over: u64| rides_out(&agents, now, left, over);
        let followed = (self.overruns).follow((now, at), sample.as_ref(), allowance, rides);
        if let Some(ended) = followed.ended {
            log_overrun(&ended);
            let _ = self.overrun_records.try_send(ended);
        }
        let sample = sample.unwrap_or_default();
        let pressed = Pressed {
            over: sample.over,
            left: followed.left,
            stalled: sample.stalled,
        };
        let in_use = matches!(
            pressure,
            Some(Pressure::Memory(PressureReading::InUse { .. }))
        );
        match in_use && followed.riding {
            true => (None, pressed),
            false => (pressure, pressed),
        }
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
        pressure: Option<(Pressure, Pressed)>,
    ) {
        if !warnings.is_empty() {
            let _ = self.warnings.try_send((now, warnings));
        }
        self.pressing
            .send_replace(pressure.map(|(pressure, overrun)| Pressing {
                pressure,
                overrun,
                config: self.config.clone(),
            }));
        let pressure = pressure.map(|(pressure, _)| pressure);
        if let Some(pressure) = pressure
            && !self.stopping
        {
            self.stopping = self.stops.try_send(pressure).is_ok();
        }
    }
}

/// The swap on disk free now, for an overrun's margin; none where that
/// cannot be read.
fn overrun_swap_free(host: &HostReadings) -> u64 {
    host.overrun_swap_free()
        .inspect_err(|error| log!("swap for an overrun's margin: {error:#}"))
        .unwrap_or(0)
}

/// Whether the running work frees `over` bytes within the margin `left` at
/// `now`, as the overrun decision weighs it.
fn rides_out(agents: &Agents, now: Instant, left: Margin, over: u64) -> bool {
    let weighed = (agents.agent_queue).weighed(now.into_std(), 0);
    let overrun = Overrun {
        bytes: over,
        margin: left,
        shedding: weighed.shedding,
        runs: weighed.runs,
        others: weighed.jobs,
    };
    overrun::decide(&overrun) == Response::RideOut
}

/// Log the overrun `ended`, which its record keeps too.
fn log_overrun(ended: &OverrunRecord) {
    log!(
        "memory overrun of up to {} MiB past the plan ended after {}s: {}, swap filled {} MiB, full stall up to {}; {}",
        ended.peak_over >> 20,
        ended.seconds,
        ended.ride,
        ended.swap_filled >> 20,
        ended
            .peak_stall
            .map_or("unread".to_owned(), |stall| format!(
                "{:.2}%",
                stall.value()
            )),
        overlapped(ended)
    );
}

/// What `ended` says of sharing memory through swap.
fn overlapped(ended: &OverrunRecord) -> String {
    let verdict = match ended.overlap {
        Some(OverlapSeen::Helped) => "sharing memory helped",
        Some(OverlapSeen::Hurt) => "sharing memory hurt",
        None => "unclear whether sharing memory helped",
    };
    match ended.pace {
        Some(pace) => format!("{verdict}, last pace {:.0}%", pace.value()),
        None => format!("{verdict}, pace unknown"),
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
            memory: memory_reading(
                &agents.host,
                settings,
                work,
                agents.agent_queue.paused_swap(),
            ),
            limited: work.is_some(),
            cpu: if settings.cpu.enabled || admission(config) {
                agents.host.cpu_ticks()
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
    host: &HostReadings,
    settings: &crate::config::overload::Overload,
    work: Option<load::WorkLimit>,
    set_aside: u64,
) -> Option<MemoryReading> {
    if !settings.memory.enabled {
        return None;
    }
    host.memory(&settings.memory_levels(), work, set_aside)
        .inspect_err(|error| log!("memory overload monitor: {error:#}"))
        .ok()
}

#[cfg(test)]
mod tests;
