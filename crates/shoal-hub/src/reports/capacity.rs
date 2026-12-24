//! The machine measures them beside its reports, so a report never waits for a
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

const MEASURE_EVERY: Duration = Duration::from_secs(15);

const AGENTS_SETTLE: Duration = Duration::from_secs(1);

const MEMORY_STEP: u64 = 1 << 30;

const BUSY_STEP: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Measured {
    pub capacity: Option<Capacity>,
    pub medians: Option<Medians>,
    pub unmeasured: Option<Unreported>,
}

struct Measurement {
    capacity: Result<Capacity>,
    medians: Option<Medians>,
}

impl Hub {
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

    pub fn capacity_changed(&self) {
        self.remeasure.notify_one();
    }

    /// Reads the battery first, which may put it at risk.
    async fn measure(&self, daemon: &dyn Daemon, origins: &mut Origins) -> Measurement {
        let host = self.host.clone();
        let low = off_runtime(move || battery::power(&host))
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

    async fn measure_medians(&self, daemon: &dyn Daemon, origins: &mut Origins) -> Result<Medians> {
        let origins = by_origin(&daemon.registrations().repositories().await?, origins).await;
        let now = UnixTime::now();
        let medians = median_durations(&self.store.state(), now);
        Ok(by_repository(medians, &origins))
    }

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

/// A repository without an origin matches no other machine's.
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

fn logged<T>(measured: Result<T>, what: &str) -> Result<T> {
    measured.inspect_err(|error| {
        log!("hub: could not measure this machine's {what} for placement: {error:#}");
    })
}

async fn off_runtime<T: Send + 'static>(
    read: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    tokio::task::spawn_blocking(read).await.ok().flatten()
}

fn moved(before: &Capacity, after: &Capacity) -> bool {
    coarse(before) != coarse(after)
}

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
