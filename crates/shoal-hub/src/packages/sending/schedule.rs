use std::time::Duration;

use tokio::{
    sync::watch,
    time::{Instant, Interval, MissedTickBehavior},
};

use crate::risk::Causes;

const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);

const AT_RISK_CHECK_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Woke {
    Tick,
    Held,
    Turn,
    Risk,
}

pub(super) struct Wakes {
    agents: watch::Receiver<u64>,
    risk: watch::Receiver<Causes>,
    tick: Interval,
    passed: Option<Instant>,
    due: Option<Instant>,
}

impl Wakes {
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

    pub(super) fn held_back(&mut self, found: Option<Instant>, every_space: bool) {
        self.due = next_due(self.due, found, every_space);
    }

    pub(super) fn release(&mut self) {
        self.due = None;
    }
}

fn next_due(due: Option<Instant>, found: Option<Instant>, every_space: bool) -> Option<Instant> {
    match (every_space, due, found) {
        (true, _, found) => found,
        (false, Some(due), Some(found)) => Some(due.min(found)),
        (false, due, found) => due.or(found),
    }
}

#[cfg(test)]
mod tests;
