//! Report slow acquisitions without giving up a waiter's place in line.
use std::{
    panic::Location,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    profile::{self, Activity, Kind, Source, Tally},
    slow_units::SlowUnit,
};
use tokio::time::Instant;

use super::Tracked;
use crate::log;

const REPORT_AFTER: Duration = Duration::from_secs(60);

struct Timing {
    since: Instant,
    source: Source,
}

// A request can time out before acquiring the gate.
impl Drop for Timing {
    fn drop(&mut self) {
        profile::step(Kind::GateWait, self.since.elapsed(), || self.source.clone());
    }
}

#[derive(Default)]
pub(super) struct Waits(Mutex<Vec<Weak<Wait>>>);

struct Wait {
    work: Activity,
    gate: &'static str,
    lock: Arc<Tracked>,
    since: Instant,
}

impl Wait {
    fn description(&self) -> String {
        self.lock.description(self.gate)
    }

    fn snapshot(&self, reaches: &impl Fn(&SpaceId) -> bool) -> Option<SlowUnit> {
        let space = self.work.space();
        if space.as_ref().is_some_and(|id| !reaches(id)) {
            return None;
        }
        let elapsed = self.since.elapsed();
        let mut tally = Tally::default();
        tally.add(Kind::GateWait, elapsed, || Source::Text(self.description()));
        Some(SlowUnit::new(
            self.work.kind,
            format!("{} still waiting", self.work.subject),
            space,
            elapsed,
            &tally,
        ))
    }
}

impl Waits {
    pub(super) async fn acquire<T>(
        &self,
        lock: &Arc<Tracked>,
        gate: &'static str,
        site: &'static Location<'static>,
        acquire: impl Future<Output = T>,
    ) -> T {
        let mut timing = Timing {
            since: Instant::now(),
            source: Source::Named(gate),
        };
        tokio::pin!(acquire);
        if let Ok(guard) = tokio::time::timeout(REPORT_AFTER, &mut acquire).await {
            return guard;
        }
        let wait = Wait {
            work: Activity::current(site),
            gate,
            lock: lock.clone(),
            since: timing.since,
        };
        let description = wait.description();
        let _live = self.report(wait, &description);
        timing.source = Source::Text(description);
        acquire.await
    }

    pub(super) fn snapshots(&self, reaches: impl Fn(&SpaceId) -> bool) -> Vec<SlowUnit> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .rev()
            .filter_map(Weak::upgrade)
            .filter_map(|wait| wait.snapshot(&reaches))
            .collect()
    }

    fn report(&self, wait: Wait, description: &str) -> Arc<Wait> {
        log!(
            "{} waiting {} for {}",
            wait.work,
            log::elapsed(wait.since.elapsed()),
            description
        );
        let wait = Arc::new(wait);
        let mut active = self.0.lock().unwrap();
        active.retain(|entry| entry.strong_count() > 0);
        active.push(Arc::downgrade(&wait));
        wait
    }
}
