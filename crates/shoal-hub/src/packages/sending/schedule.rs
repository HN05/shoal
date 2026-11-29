//! When a machine looks at its spaces for packages to send: as turns end,
//! as it becomes or stops being at risk, once a package held back may go,
//! and every [`CHECK_EVERY`], or every [`AT_RISK_CHECK_EVERY`] while it is
//! at risk.
use std::time::Duration;

use tokio::{
    sync::watch,
    time::{Instant, Interval, MissedTickBehavior},
};

use crate::risk::Causes;

/// How often a machine looks at every space, for what changed without a
/// turn of its agent ending.
const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);

/// How often a machine at risk looks at every space.
const AT_RISK_CHECK_EVERY: Duration = Duration::from_secs(60);

/// What woke a machine to look at its spaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Woke {
    /// A minute passed.
    Tick,
    /// A package held back as recent may go.
    Held,
    /// An agent's turn may have ended.
    Turn,
    /// It became or stopped being at risk.
    Risk,
}

/// What wakes a machine to look at its spaces, and when it last looked at
/// every one.
pub(super) struct Wakes {
    agents: watch::Receiver<u64>,
    risk: watch::Receiver<Causes>,
    tick: Interval,
    /// When it last looked at every space.
    passed: Option<Instant>,
    /// When the first package held back as recent may go.
    due: Option<Instant>,
}

impl Wakes {
    /// Wakes on changes of `agents` and of `risk`, besides the times.
    pub(super) fn new(agents: watch::Receiver<u64>, risk: watch::Receiver<Causes>) -> Self {
        let mut tick = tokio::time::interval(AT_RISK_CHECK_EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self {
            agents,
            risk,
            tick,
            passed: None,
            due: None,
        }
    }

    /// The next wake. A watch that ended wakes nothing more.
    pub(super) async fn next(&mut self) -> Woke {
        let due = self.due;
        let held = async {
            match due {
                Some(due) => tokio::time::sleep_until(due).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = self.tick.tick() => Woke::Tick,
            () = held => Woke::Held,
            changed = self.agents.changed() => {
                if changed.is_err() {
                    std::future::pending::<()>().await;
                }
                Woke::Turn
            }
            changed = self.risk.changed() => {
                if changed.is_err() {
                    std::future::pending::<()>().await;
                }
                Woke::Risk
            }
        }
    }

    /// Whether the look after `woke` takes every space, rather than those
    /// whose turns ended, at `now`, for a machine `at_risk` or not;
    /// recording such a look.
    pub(super) fn every_space(&mut self, woke: Woke, at_risk: bool, now: Instant) -> bool {
        let check_every = match at_risk {
            true => AT_RISK_CHECK_EVERY,
            false => CHECK_EVERY,
        };
        let every = match woke {
            Woke::Held | Woke::Risk => true,
            Woke::Tick => (self.passed).is_none_or(|passed| now - passed >= check_every),
            Woke::Turn => false,
        };
        if every {
            self.passed = Some(now);
        }
        every
    }

    /// Keep what a look over every space, or with `every_space` false over
    /// those whose turns ended, `found` held back as recent.
    pub(super) fn held_back(&mut self, found: Option<Instant>, every_space: bool) {
        self.due = next_due(self.due, found, every_space);
    }

    /// Hold nothing back, as while the machine sends no packages.
    pub(super) fn release(&mut self) {
        self.due = None;
    }
}

/// When to look at every space again for the packages held back as recent.
/// A pass over every space sets it to what it `found`. A pass over only the
/// spaces whose turns ended keeps the earlier of that and the time `due`
/// before.
fn next_due(due: Option<Instant>, found: Option<Instant>, every_space: bool) -> Option<Instant> {
    match (every_space, due, found) {
        (true, _, found) => found,
        (false, Some(due), Some(found)) => Some(due.min(found)),
        (false, due, found) => due.or(found),
    }
}

#[cfg(test)]
mod tests;
