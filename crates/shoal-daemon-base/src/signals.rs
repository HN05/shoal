//! What wakes the daemon's waits and background tasks when the state they
//! read changes. Each change is announced after it is stored, and each wait
//! subscribes before reading, so a change in between still wakes it.
use std::ops::BitOr;
use tokio::sync::{Notify, futures::Notified, watch};

/// A wait or background task that [`Signals`] wakes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// The waits for a space's messages.
    Messages,
    /// The waits for a post, once a thread changed.
    Threads,
    /// The watches, once a background poll queued item updates.
    ItemUpdates,
    /// The waits for an idle agent's updates, once an agent's state changed
    /// or something was delivered to it.
    Agents,
    /// The cleanup sweep, to run now.
    Cleanup,
    /// The environment check, to run again after the config was reloaded.
    Environment,
    /// Turn retry delivery, since a retry was scheduled.
    TurnRetry,
    /// The wake timers' loop, since a timer was set.
    WakeTimers,
    /// Stopped-agent reconciliation, since an execution became unknown.
    ExecutionUnknown,
    /// The search for the reports hooks left, since a wrapper they may wait
    /// for reattached.
    LostReports,
    /// The waits for a claim, once a claim was released.
    Claims,
    HubOutbox,
    /// The work on the requests moves left, since some of it could not
    /// finish.
    MovedRequests,
    /// The work on the requests ended deciders released, since some of it
    /// could not finish.
    ReleasedRequests,
}

impl Wake {
    const ALL: [Self; 14] = [
        Self::Messages,
        Self::Threads,
        Self::ItemUpdates,
        Self::Agents,
        Self::Cleanup,
        Self::Environment,
        Self::TurnRetry,
        Self::WakeTimers,
        Self::ExecutionUnknown,
        Self::LostReports,
        Self::Claims,
        Self::HubOutbox,
        Self::MovedRequests,
        Self::ReleasedRequests,
    ];

    fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// The waits a committed change wakes, which [`Signals::wake`] wakes once.
#[must_use]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wakes(u16);

impl Wakes {
    pub fn contains(self, wake: Wake) -> bool {
        self.0 & wake.bit() != 0
    }

    fn iter(self) -> impl Iterator<Item = Wake> {
        Wake::ALL
            .into_iter()
            .filter(move |wake| self.contains(*wake))
    }
}

impl From<Wake> for Wakes {
    fn from(wake: Wake) -> Self {
        Self(wake.bit())
    }
}

impl<W: Into<Wakes>> BitOr<W> for Wakes {
    type Output = Self;

    fn bitor(self, other: W) -> Self {
        Self(self.0 | other.into().0)
    }
}

/// The daemon's waits and background tasks, which only [`Signals::wake`]
/// wakes. A stored change's wakes come from the follow-ups its writer
/// returns, which its subsystem's run method passes here after the commit.
#[derive(Default)]
pub struct Signals {
    messages: Counter,
    threads: Counter,
    item_updates: Counter,
    agents: Counter,
    cleanup: Notify,
    environment: Notify,
    turn_retry: Notify,
    wake_timers: Notify,
    execution_unknown: Notify,
    lost_reports: Notify,
    claims: Counter,
    hub_outbox: Notify,
    moved_requests: Notify,
    released_requests: Notify,
}

impl Signals {
    pub fn wake(&self, wakes: Wakes) {
        for wake in wakes.iter() {
            match wake {
                Wake::Messages => self.messages.advance(),
                Wake::Threads => self.threads.advance(),
                Wake::ItemUpdates => self.item_updates.advance(),
                Wake::Agents => self.agents.advance(),
                Wake::Cleanup => self.cleanup.notify_one(),
                Wake::Environment => self.environment.notify_one(),
                Wake::TurnRetry => self.turn_retry.notify_one(),
                Wake::WakeTimers => self.wake_timers.notify_one(),
                Wake::ExecutionUnknown => self.execution_unknown.notify_one(),
                Wake::LostReports => self.lost_reports.notify_one(),
                Wake::Claims => self.claims.advance(),
                Wake::HubOutbox => self.hub_outbox.notify_one(),
                Wake::MovedRequests => self.moved_requests.notify_one(),
                Wake::ReleasedRequests => self.released_requests.notify_one(),
            }
        }
    }

    pub fn watch_messages(&self) -> watch::Receiver<u64> {
        self.messages.subscribe()
    }

    pub fn watch_threads(&self) -> watch::Receiver<u64> {
        self.threads.subscribe()
    }

    pub fn watch_item_updates(&self) -> watch::Receiver<u64> {
        self.item_updates.subscribe()
    }

    pub fn watch_agents(&self) -> watch::Receiver<u64> {
        self.agents.subscribe()
    }

    pub fn cleanup_woken(&self) -> Notified<'_> {
        self.cleanup.notified()
    }

    pub fn environment_recheck(&self) -> Notified<'_> {
        self.environment.notified()
    }

    pub fn turn_retry_woken(&self) -> Notified<'_> {
        self.turn_retry.notified()
    }

    pub fn wake_timer_set(&self) -> Notified<'_> {
        self.wake_timers.notified()
    }

    pub fn execution_unknown(&self) -> Notified<'_> {
        self.execution_unknown.notified()
    }

    pub fn lost_reports_woken(&self) -> Notified<'_> {
        self.lost_reports.notified()
    }

    pub fn hub_outbox_woken(&self) -> Notified<'_> {
        self.hub_outbox.notified()
    }

    pub fn moved_requests_woken(&self) -> Notified<'_> {
        self.moved_requests.notified()
    }

    pub fn released_requests_woken(&self) -> Notified<'_> {
        self.released_requests.notified()
    }

    pub fn watch_claims(&self) -> watch::Receiver<u64> {
        self.claims.subscribe()
    }
}

/// A count that wakes its subscribers each time it advances.
#[derive(Default)]
struct Counter(watch::Sender<u64>);

impl Counter {
    fn advance(&self) {
        self.0.send_modify(|count| *count += 1);
    }

    fn subscribe(&self) -> watch::Receiver<u64> {
        self.0.subscribe()
    }
}

#[cfg(test)]
mod tests;
