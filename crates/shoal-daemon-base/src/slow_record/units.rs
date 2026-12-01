//! Units of work: timing each, with the space it acts for, and keeping
//! the slow ones in the daemon's record.
use std::cell::RefCell;

use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    profile::{self, Span},
    slow_units::{THRESHOLD, UnitKind},
};
use tokio::time::Instant;

use super::RECORD;

tokio::task_local! {
    /// The space the unit of work the task does acts for, once known.
    static ACTING_FOR: RefCell<Option<SpaceId>>;
}

/// A unit of work about to run.
pub struct Unit {
    pub kind: UnitKind,
    pub subject: String,
    pub counted: Counted,
    /// The space it acts for, when known before it runs.
    pub space: Option<SpaceId>,
    /// Who it acts for when nothing names its space, such as its scoped
    /// caller, read only once it was slow.
    pub owner: Option<Owner>,
}

/// The lookup of the space a unit acts for when nothing named it.
pub type Owner = BoxFuture<'static, Option<SpaceId>>;

/// Which time of a unit counts toward the threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    /// The time it took.
    Elapsed,
    /// Only the time of its own steps, for a unit that keeps a connection
    /// open, such as a wait or a stream.
    OwnSteps,
}

impl Unit {
    pub fn new(kind: UnitKind, subject: impl Into<String>) -> Self {
        Self {
            kind,
            subject: subject.into(),
            counted: Counted::Elapsed,
            space: None,
            owner: None,
        }
    }

    /// A pass of the background loop `name`.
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
}

/// Do `work` as `unit`, the work of `span`, and keep it in the daemon's
/// record when it is slow.
pub async fn timed<F: Future>(mut unit: Unit, span: &Option<Span>, work: F) -> F::Output {
    let started = Instant::now();
    let acting = RefCell::new(unit.space.clone());
    // Boxed, so a unit holds a pointer instead of its work's state: units
    // nest inside loops and connections whose futures would otherwise
    // overflow a debug build's worker stack.
    let work = Box::pin(work);
    let tallied = ACTING_FOR.scope(acting, async {
        let (output, tally) = profile::within(span, work).await;
        (output, tally, ACTING_FOR.with(|space| space.take()))
    });
    let (output, tally, space) = tallied.await;
    let total = match unit.counted {
        Counted::Elapsed => started.elapsed(),
        Counted::OwnSteps => tally.own_work(),
    };
    let space = match (space, unit.owner.take()) {
        (None, Some(owner)) if total > THRESHOLD => owner.await,
        (space, _) => space,
    };
    RECORD.finish(unit, space, total, &tally);
    output
}

/// [`timed`] for a pass of the background loop `name`, without a span.
pub async fn pass<F: Future>(name: &str, work: F) -> F::Output {
    timed(Unit::pass(name), &None, work).await
}

/// Record that the unit of work this task does acts for `space`.
pub fn acts_for(space: SpaceId) {
    let _ = ACTING_FOR.try_with(|acting| *acting.borrow_mut() = Some(space));
}
