//! Holding requests back from a host the network did not reach: for a
//! while after a failure to resolve, connect or complete TLS, longer after
//! each further one, until one request gets through again.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use shoal_time::UnixTime;
use tokio::time::Instant;

/// The hold after the first failure, doubled after each further one.
const FIRST_HOLD: Duration = Duration::from_secs(30);
const LONGEST_HOLD: Duration = Duration::from_secs(5 * 60);

/// The hosts on hold, which every account's requests share, since the
/// network fails alike for all of them.
#[derive(Clone, Default)]
pub(crate) struct Holds(Arc<Mutex<HashMap<String, Hold>>>);

struct Hold {
    until: Instant,
    /// How long the hold lasted, which the next failure doubles.
    length: Duration,
    /// Until when the request that checks the host after the hold may
    /// run, while one does.
    probe: Option<Instant>,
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
    probe: bool,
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
        let mut holds = self.lock();
        let probe = match holds.get_mut(&host) {
            None => false,
            Some(hold) => {
                let ends = match hold.probe {
                    Some(probe) => probe.max(hold.until),
                    None => hold.until,
                };
                if now < ends {
                    return Err(Unreachable {
                        until: UnixTime::now() + ends.duration_since(now),
                        host,
                    });
                }
                hold.probe = Some(now + bound);
                true
            }
        };
        drop(holds);
        Ok(Admission {
            holds: self.clone(),
            host,
            probe,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Hold>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Admission {
    /// The host answered: its hold ends and its backoff starts over.
    pub(crate) fn answered(self) {
        self.holds.lock().remove(&self.host);
    }

    /// The network did not reach the host at `now`. A request let through
    /// before the hold that started meanwhile leaves it as it is.
    pub(crate) fn unreached(self, now: Instant) {
        let mut holds = self.holds.lock();
        let length = match holds.get(&self.host) {
            Some(hold) if !self.probe && now < hold.until => return,
            Some(hold) => (hold.length * 2).min(LONGEST_HOLD),
            None => FIRST_HOLD,
        };
        let hold = Hold {
            until: now + length,
            length,
            probe: None,
        };
        holds.insert(self.host.clone(), hold);
    }
}

impl Drop for Admission {
    fn drop(&mut self) {
        if !self.probe {
            return;
        }
        if let Some(hold) = self.holds.lock().get_mut(&self.host) {
            hold.probe = None;
        }
    }
}

#[cfg(test)]
mod tests;
