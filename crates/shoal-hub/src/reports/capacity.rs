//! What a machine's reports carry of its capacity and runs. The machine
//! measures them beside its reports, so a report never waits for a
//! measurement.
use std::{collections::BTreeMap, convert::Infallible, time::Duration};

use anyhow::Result;

use shoal_daemon_base::run_usage::{MedianDuration, median_durations};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    hub::placement::{Unreportable, Unreported},
    model::Repository,
    placement::{
        snapshot::{Capacity, Demand, SeedDelay},
        speeds::Medians,
    },
};
use tokio::sync::watch;

use super::summaries::Origins;
use crate::{Hub, battery, daemon::Daemon, log, time::UnixTime};

/// How often a machine measures its capacity.
const MEASURE_EVERY: Duration = Duration::from_secs(15);

/// How long a machine lets the agents that start or end here settle before
/// it measures again, so a burst of them makes one measurement.
const AGENTS_SETTLE: Duration = Duration::from_secs(1);

/// How far the memory new work may use moves before a report goes.
const MEMORY_STEP: u64 = 1 << 30;

/// How far the time a repository kept the machine busy moves before a
/// report goes.
const BUSY_STEP: Duration = Duration::from_secs(60 * 60);

/// What a machine last measured of itself: its capacity and the medians of
/// its runs, each none before it measured it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Measured {
    pub capacity: Option<Capacity>,
    pub medians: Option<Medians>,
    /// Why the last measurement of the capacity failed, while the machine
    /// has none from before.
    pub unmeasured: Option<Unreported>,
}

/// What a machine measured of itself, the medians none where it could not.
struct Measurement {
    capacity: Result<Capacity>,
    medians: Option<Medians>,
}

impl Hub {
    /// Measure this machine's capacity and runs into `measured` every
    /// [`MEASURE_EVERY`], at once when [told it changed](Self::capacity_changed),
    /// and once the agents that start or end here [settle](AGENTS_SETTLE).
    /// Receivers hear of a measurement when the capacity moved enough to place
    /// by, when the medians changed, and the first time. A failed measurement
    /// of the capacity or the medians keeps the one before.
    pub(super) async fn keep_measuring(
        &self,
        daemon: &dyn Daemon,
        measured: watch::Sender<Measured>,
    ) -> Infallible {
        let mut origins = Origins::default();
        let mut agents = daemon.signals().watch_agents();
        loop {
            let measuring = self.measure(daemon, &mut origins);
            let measurement = self.slow_record.pass("hub capacity", measuring).await;
            measured.send_if_modified(|current| current.take(measurement));
            tokio::select! {
                () = tokio::time::sleep(MEASURE_EVERY) => {}
                () = self.remeasure.notified() => {}
                Ok(()) = agents.changed() => {
                    tokio::time::sleep(AGENTS_SETTLE).await;
                    agents.borrow_and_update();
                }
            }
        }
    }

    /// Measure this machine's capacity again at once, since its admission
    /// changed, as once its user paused or unpaused it, or whether it is at
    /// risk.
    pub fn capacity_changed(&self) {
        self.remeasure.notify_one();
    }

    /// What this machine measures of itself now, logging what it could not.
    /// It reads its battery first, which may put it at risk.
    async fn measure(&self, daemon: &dyn Daemon, origins: &mut Origins) -> Measurement {
        let low = off_runtime(battery::power)
            .await
            .is_some_and(|power| power.low());
        self.risk.set(|causes| causes.low_battery = low);
        let capacity = self.measure_capacity(daemon, origins).await;
        let medians = self.measure_medians(daemon, origins).await;
        Measurement {
            capacity: logged(capacity, "queue"),
            medians: logged(medians, "runs").ok(),
        }
    }

    /// This machine's capacity now: its queue's room as `daemon` reads it,
    /// with its repositories, what a launch there and outside one starts,
    /// what each repository asks of it and whether it is at risk, which the hub's own
    /// machine never is.
    async fn measure_capacity(
        &self,
        daemon: &dyn Daemon,
        origins: &mut Origins,
    ) -> Result<Capacity> {
        let room = daemon.queue().queue_room().await?;
        let mut launchable = self.launchable(daemon, origins).await?;
        let demand = self.demand_by_origin(daemon, origins).await?;
        let seed_delays = self.seed_delays_by_origin(daemon, origins).await?;
        for registered in &mut launchable.repositories {
            registered.demand = demand.get(&registered.origin).copied().unwrap_or_default();
            registered.seed_delay = seed_delays.get(&registered.origin).copied();
        }
        Ok(Capacity {
            repositories: launchable.repositories,
            launches: launchable.launches,
            at_risk: !self.is_hub(daemon) && self.at_risk(),
            ..room
        })
    }

    /// The medians of this machine's runs, by the origins of their
    /// repositories.
    async fn measure_medians(&self, daemon: &dyn Daemon, origins: &mut Origins) -> Result<Medians> {
        let origins = by_origin(&daemon.registrations().repositories().await?, origins).await;
        let now = UnixTime::now();
        let medians = median_durations(&self.store.state(), now);
        Ok(by_repository(medians, &origins))
    }

    /// What the repositories of each origin ask of this machine, summed
    /// over its registrations of one origin.
    async fn demand_by_origin(
        &self,
        daemon: &dyn Daemon,
        origins: &mut Origins,
    ) -> Result<BTreeMap<String, Demand>> {
        let origins = by_origin(&daemon.registrations().repositories().await?, origins).await;
        let mut demand = BTreeMap::new();
        for (id, asked) in daemon.queue().repository_demand().await? {
            if let Some(origin) = origins.get(&id) {
                *demand.entry(origin.clone()).or_default() += asked;
            }
        }
        Ok(demand)
    }
}

impl Hub {
    /// How long until this machine's seed of each origin holds its default
    /// branch's tip, the shortest over its registrations of one origin,
    /// leaving out those it cannot tell.
    async fn seed_delays_by_origin(
        &self,
        daemon: &dyn Daemon,
        origins: &mut Origins,
    ) -> Result<BTreeMap<String, SeedDelay>> {
        let origins = by_origin(&daemon.registrations().repositories().await?, origins).await;
        let mut delays: BTreeMap<String, SeedDelay> = BTreeMap::new();
        for (id, origin) in origins {
            let Some(delay) = self.seed_delay(daemon, &id) else {
                continue;
            };
            let shortest = delays.entry(origin).or_insert(delay);
            *shortest = (*shortest).min(delay);
        }
        Ok(delays)
    }
}

impl Measured {
    /// Take `measurement` in, keeping what it lacks; whether receivers hear
    /// of it.
    fn take(&mut self, measurement: Measurement) -> bool {
        let Measurement { capacity, medians } = measurement;
        let (capacity, unmeasured) = match capacity {
            Ok(capacity) => (Some(capacity), None),
            Err(error) => (None, Some(Unreported::new(Unreportable::Measure, &error))),
        };
        let moved = capacity.as_ref().is_some_and(|capacity| {
            (self.capacity.as_ref()).is_none_or(|current| moved(current, capacity))
        });
        let ran = medians.is_some() && medians != self.medians;
        self.capacity = capacity.or(self.capacity.take());
        let unmeasured = unmeasured.filter(|_| self.capacity.is_none());
        let changed = moved || ran || self.unmeasured != unmeasured;
        self.medians = medians.or(self.medians.take());
        self.unmeasured = unmeasured;
        changed
    }
}

/// The origin of each of `repositories` that has one.
async fn by_origin(
    repositories: &[Repository],
    origins: &mut Origins,
) -> BTreeMap<RepositoryId, String> {
    let mut by_origin = BTreeMap::new();
    for repository in repositories {
        if let Some(origin) = origins.of(repository).await.origin {
            by_origin.insert(repository.id.clone(), origin);
        }
    }
    by_origin
}

/// `medians` by the origins of their repositories, leaving out those of a
/// repository without one, which matches no other machine's.
fn by_repository(
    medians: Vec<MedianDuration>,
    origins: &BTreeMap<RepositoryId, String>,
) -> Medians {
    let mut by_origin = Medians::default();
    for median in medians {
        if let Some(origin) = origins.get(&median.repository) {
            let runs = by_origin.0.entry(origin.clone()).or_default();
            runs.insert(median.run, median.seconds);
        }
    }
    by_origin
}

/// `measured`, whose failure the log records as a failure to measure this
/// machine's `what`.
fn logged<T>(measured: Result<T>, what: &str) -> Result<T> {
    measured.inspect_err(|error| {
        log!("hub: could not measure this machine's {what} for placement: {error:#}");
    })
}

/// `read`, run off the runtime, none when it could not run.
async fn off_runtime<T: Send + 'static>(read: fn() -> Option<T>) -> Option<T> {
    tokio::task::spawn_blocking(read).await.ok().flatten()
}

/// Whether `after` differs from `before` enough to place by: in anything
/// but the memory new work may use, how long each repository kept the
/// machine busy and its seed delays, or in those by [`MEMORY_STEP`],
/// [`BUSY_STEP`] and [`SEED_DELAY_STEP`].
///
/// [`SEED_DELAY_STEP`]: shoal_protocol::placement::snapshot::SEED_DELAY_STEP
fn moved(before: &Capacity, after: &Capacity) -> bool {
    coarse(before) != coarse(after)
}

/// `capacity` with the memory new work may use in [`MEMORY_STEP`]s, each
/// repository's busy time in [`BUSY_STEP`]s and its seed delay in
/// [`SEED_DELAY_STEP`]s.
///
/// [`SEED_DELAY_STEP`]: shoal_protocol::placement::snapshot::SEED_DELAY_STEP
fn coarse(capacity: &Capacity) -> Capacity {
    let mut coarse = capacity.clone();
    coarse.memory_free = (coarse.memory_free).map(|memory| memory / MEMORY_STEP);
    for registered in &mut coarse.repositories {
        registered.demand.busy_seconds /= BUSY_STEP.as_secs();
        registered.seed_delay = registered.seed_delay.map(SeedDelay::in_steps);
    }
    coarse
}

#[cfg(test)]
mod tests;
