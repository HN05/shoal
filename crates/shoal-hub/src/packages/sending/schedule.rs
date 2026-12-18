use std::{collections::HashSet, time::Duration};

use shoal_ids::space_ids::SpaceId;
use tokio::{
    sync::watch,
    time::{Instant, Interval, MissedTickBehavior},
};

use crate::{reports::Taken, risk::Causes};

const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);

const AT_RISK_CHECK_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Woke {
    Tick,
    Held,
    Turn,
    Risk,
    Listed,
}

#[derive(Debug, Default)]
pub(super) struct HeldBack {
    pub due: Option<Instant>,
    pub unlisted: HashSet<SpaceId>,
}

pub(super) struct Wakes {
    agents: watch::Receiver<u64>,
    risk: watch::Receiver<Causes>,
    reports: watch::Receiver<Taken>,
    tick: Interval,
    passed: Option<Instant>,
    held: HeldBack,
}

impl Wakes {
    pub(super) fn new(
        agents: watch::Receiver<u64>,
        risk: watch::Receiver<Causes>,
        reports: watch::Receiver<Taken>,
    ) -> Self {
        let mut tick = tokio::time::interval(AT_RISK_CHECK_EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self {
            agents,
            risk,
            reports,
            tick,
            passed: None,
            held: HeldBack::default(),
        }
    }

    pub(super) async fn next(&mut self) -> Woke {
        let due = self.held.due;
        let held = async {
            match due {
                Some(due) => tokio::time::sleep_until(due).await,
                None => std::future::pending().await,
            }
        };
        let listed = any_listed(&mut self.reports, &self.held.unlisted);
        tokio::select! {
            _ = self.tick.tick() => Woke::Tick,
            () = held => Woke::Held,
            () = listed => Woke::Listed,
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
            Woke::Held | Woke::Risk | Woke::Listed => true,
            Woke::Tick => (self.passed).is_none_or(|passed| now - passed >= check_every),
            Woke::Turn => false,
        };
        if every {
            self.passed = Some(now);
        }
        every
    }

    pub(super) fn held_back(&mut self, found: HeldBack, every_space: bool) {
        self.held.due = next_due(self.held.due, found.due, every_space);
        match every_space {
            true => self.held.unlisted = found.unlisted,
            false => self.held.unlisted.extend(found.unlisted),
        }
    }

    pub(super) fn release(&mut self) {
        self.held = HeldBack::default();
    }
}

async fn any_listed(reports: &mut watch::Receiver<Taken>, unlisted: &HashSet<SpaceId>) {
    if !unlisted.is_empty() {
        let listed = reports.wait_for(|taken| unlisted.iter().any(|id| taken.lists(id)));
        if listed.await.is_ok() {
            return;
        }
    }
    std::future::pending().await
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
