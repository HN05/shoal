pub use shoal_protocol::profile::ActsFor;

use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    profile::{Activity, Span, Tally, UnitWaits},
    slow_units::{THRESHOLD, UnitKind},
};
use tokio::time::Instant;

use super::SlowRecord;

pub struct Unit {
    pub kind: UnitKind,
    pub subject: String,
    pub counted: Counted,
    pub space: Option<SpaceId>,
    pub learned: ActsFor,
    waits: UnitWaits,
    pub owner: Option<Owner>,
}

pub type Owner = BoxFuture<'static, Option<SpaceId>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    Elapsed,
    /// For a unit that keeps a connection open, such as a wait or a stream.
    OwnSteps,
}

impl Unit {
    pub fn new(kind: UnitKind, subject: impl Into<String>) -> Self {
        Self {
            kind,
            subject: subject.into(),
            counted: Counted::Elapsed,
            space: None,
            learned: ActsFor::default(),
            waits: UnitWaits::default(),
            owner: None,
        }
    }

    pub(super) fn activity(&self) -> Activity {
        Activity {
            kind: self.kind,
            subject: self.subject.clone(),
            named: self.space.clone(),
            learned: self.learned.clone(),
            waits: self.waits.clone(),
        }
    }

    pub fn pass(name: &str) -> Self {
        Self::new(UnitKind::Pass, name)
    }

    pub fn counting(self, counted: Counted) -> Self {
        Self { counted, ..self }
    }

    pub fn acting_for(self, space: Option<SpaceId>) -> Self {
        Self { space, ..self }
    }

    pub fn owned_by(self, owner: Owner) -> Self {
        Self {
            owner: Some(owner),
            ..self
        }
    }

    pub fn start(self) -> Timing {
        Timing {
            unit: self,
            started: Instant::now(),
            tally: Tally::default(),
        }
    }
}

#[must_use]
pub struct Timing {
    unit: Unit,
    started: Instant,
    tally: Tally,
}

impl Timing {
    pub async fn run<F: Future>(&mut self, span: &Option<Span>, work: F) -> F::Output {
        // Boxing the work keeps nested units within a debug worker's stack.
        let tally = std::mem::take(&mut self.tally);
        let activity = self.unit.activity();
        let (output, tally) = tally.within(span, Some(activity), Box::pin(work)).await;
        self.tally = tally;
        output
    }
}

impl SlowRecord {
    pub async fn timed<F: Future>(&self, unit: Unit, span: &Option<Span>, work: F) -> F::Output {
        let work = Box::pin(self.running.run(&unit, work));
        let mut timing = unit.start();
        let output = timing.run(span, work).await;
        self.record(timing).await;
        output
    }

    pub async fn record(&self, timing: Timing) {
        let Timing {
            mut unit,
            started,
            tally,
        } = timing;
        let space = unit.learned.get().or(unit.space.take());
        let total = match unit.counted {
            Counted::Elapsed => started.elapsed(),
            Counted::OwnSteps => tally.own_work(),
        };
        let space = match (space, unit.owner.take()) {
            (None, Some(owner)) if total > THRESHOLD => owner.await,
            (space, _) => space,
        };
        self.finish(unit, space, total, &tally);
    }

    pub async fn pass<F: Future>(&self, name: &str, work: F) -> F::Output {
        self.timed(Unit::pass(name), &None, work).await
    }
}
