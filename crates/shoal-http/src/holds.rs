//! Holding requests back from a host the network did not reach: for a
//! while after a failure to resolve, connect or complete TLS, longer after
//! each further one, until one request gets through again.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use backon::ExponentialBuilder;
use shoal_time::UnixTime;
use tokio::time::Instant;

/// How long a host is held after each failure in a row.
fn hold_lengths() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(30))
        .with_max_delay(Duration::from_secs(5 * 60))
}

/// The hosts on hold, which every account's requests share, since the
/// network fails alike for all of them.
#[derive(Clone, Default)]
pub(crate) struct Holds(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    hosts: HashMap<String, Hold>,
    /// Counts the probes let through, which number them.
    probes: u64,
}

struct Hold {
    until: Instant,
    /// The failures in a row that put the host on hold.
    failures: u32,
    /// The request that checks the host after the hold, while one does.
    probe: Option<Probe>,
}

impl Hold {
    /// The hold that `failures` in a row, the last at `now`, start.
    fn after(failures: u32, now: Instant) -> Self {
        let hold = Self {
            until: now,
            failures,
            probe: None,
        };
        Self {
            until: now + hold.length(),
            ..hold
        }
    }

    fn length(&self) -> Duration {
        shoal_retry::delay_before(hold_lengths(), self.failures)
    }
}

struct Probe {
    number: u64,
    /// Until when it may run before the next request checks the host
    /// instead.
    deadline: Instant,
}

/// A request to a host on hold, refused without touching the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreachable {
    pub host: String,
    pub until: UnixTime,
}

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} did not answer; Shoal sends it nothing until {}",
            self.host,
            self.until.local_seconds()
        )
    }
}

impl std::error::Error for Unreachable {}

/// A request let through to a host. Dropping it without an outcome, such
/// as a request cancelled, lets the next request check the host.
pub(crate) struct Admission {
    holds: Holds,
    host: String,
    /// The number of the probe it is, if it checks the host after a hold.
    probe: Option<u64>,
}

impl Holds {
    /// Let a request to `host`, which may take until `bound` to answer,
    /// through at `now`, or refuse it while the host is on hold or another
    /// request checks it.
    pub(crate) fn admit(
        &self,
        host: &str,
        now: Instant,
        bound: Duration,
    ) -> Result<Admission, Unreachable> {
        let host = host.to_ascii_lowercase();
        let mut state = self.lock();
        let State { hosts, probes } = &mut *state;
        let probe = match hosts.get_mut(&host) {
            None => None,
            Some(hold) => {
                let ends = match &hold.probe {
                    Some(probe) => probe.deadline.max(hold.until),
                    None => hold.until,
                };
                if now < ends {
                    return Err(Unreachable {
                        until: UnixTime::now() + ends.duration_since(now),
                        host,
                    });
                }
                *probes += 1;
                hold.probe = Some(Probe {
                    number: *probes,
                    deadline: now + bound,
                });
                Some(*probes)
            }
        };
        drop(state);
        Ok(Admission {
            holds: self.clone(),
            host,
            probe,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Admission {
    /// The host answered: its hold ends and its backoff starts over.
    pub(crate) fn answered(self) {
        self.holds.lock().hosts.remove(&self.host);
    }

    /// The network did not reach the host at `now`. A request that no
    /// longer checks the host, such as one let through before the hold
    /// that started meanwhile, leaves the hold as it is.
    pub(crate) fn unreached(self, now: Instant) {
        let mut state = self.holds.lock();
        let holds = &mut state.hosts;
        let failures = match holds.get(&self.host) {
            Some(hold) if !self.checks(hold) && now < hold.until => return,
            Some(hold) => hold.failures.saturating_add(1),
            None => 1,
        };
        let hold = Hold::after(failures, now);
        holds.insert(self.host.clone(), hold);
    }
}

impl Admission {
    /// Whether it is the probe that checks the host after `hold`.
    fn checks(&self, hold: &Hold) -> bool {
        (self.probe).is_some_and(|number| {
            hold.probe
                .as_ref()
                .is_some_and(|probe| probe.number == number)
        })
    }
}

impl Drop for Admission {
    /// Free the check for the next request, unless a later probe took it
    /// over once this one outlasted its deadline.
    fn drop(&mut self) {
        if self.probe.is_none() {
            return;
        }
        let mut state = self.holds.lock();
        if let Some(hold) = state.hosts.get_mut(&self.host)
            && self.checks(hold)
        {
            hold.probe = None;
        }
    }
}

#[cfg(test)]
mod tests;
