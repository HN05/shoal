//! The units of work that run now, with what each waits for.
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::profile::Activity;
use shoal_protocol::running_units::{RunningUnit, UnitName, UnitWait};
use shoal_protocol::slow_units::THRESHOLD;
use shoal_protocol::time::UnixTime;
use tokio::time::Instant;

use super::units::{Counted, Unit};

#[derive(Default)]
pub(super) struct RunningUnits(Mutex<Vec<Weak<Running>>>);

struct Running {
    activity: Activity,
    counted: Counted,
    started: UnixTime,
    since: Instant,
}

impl Running {
    /// Whether it says why its space's work takes long: a unit that keeps a
    /// connection open does so only while it waits.
    fn explains(&self, wait: Option<&UnitWait>, elapsed: Duration) -> bool {
        let works = self.counted == Counted::Elapsed || wait.is_some();
        works && elapsed > THRESHOLD && !self.activity.waits.are_current()
    }
}

impl RunningUnits {
    /// Run `work` as `unit`, listed until it ends.
    pub(super) fn run<F: Future>(
        &self,
        unit: &Unit,
        work: F,
    ) -> impl Future<Output = F::Output> + use<F> {
        let running = Arc::new(Running {
            activity: unit.activity(),
            counted: unit.counted,
            started: UnixTime::now(),
            since: Instant::now(),
        });
        self.list(&running);
        async move {
            let _listed = running;
            work.await
        }
    }

    fn list(&self, running: &Arc<Running>) {
        let mut units = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        units.retain(|unit| unit.strong_count() > 0);
        units.push(Arc::downgrade(running));
    }

    fn all(&self) -> Vec<Arc<Running>> {
        let units = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        units.iter().filter_map(Weak::upgrade).collect()
    }

    /// The units that act for `space` and take long, the oldest first,
    /// except the one that asks.
    pub(super) fn of_space(&self, space: &SpaceId) -> Vec<RunningUnit> {
        (self.all().iter())
            .filter(|unit| unit.activity.space().as_ref() == Some(space))
            .filter_map(|unit| {
                let waits = unit.activity.waits.oldest();
                let explains = unit.explains(waits.as_ref(), unit.since.elapsed());
                explains.then(|| RunningUnit {
                    unit: UnitName::from(&unit.activity),
                    started: unit.started,
                    waits,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
