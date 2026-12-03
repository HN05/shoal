//! A resolver that keeps each host's addresses for a while, whatever TTL
//! the system's resolver gives them, and the last answer while new lookups
//! fail.
use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use futures_util::future::BoxFuture;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use tokio::time::Instant;

/// How long an answer stands before the next new connection looks the host
/// up again.
const FRESH: Duration = Duration::from_secs(5 * 60);
/// How long after it was fetched an answer stands in for lookups that fail.
const STALE: Duration = Duration::from_secs(60 * 60);

/// Looks a host up, such as through the system's resolver.
pub trait Lookup: Send + Sync + 'static {
    fn lookup(&self, host: String) -> BoxFuture<'static, io::Result<Vec<IpAddr>>>;
}

/// The system's resolver, as `getaddrinfo` reaches it.
pub struct SystemLookup;

impl Lookup for SystemLookup {
    fn lookup(&self, host: String) -> BoxFuture<'static, io::Result<Vec<IpAddr>>> {
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((host.as_str(), 0)).await?;
            Ok(addresses.map(|address| address.ip()).collect())
        })
    }
}

/// The addresses of each host looked up, shared by every connection.
pub(crate) struct Resolver {
    lookup: Arc<dyn Lookup>,
    hosts: Mutex<HashMap<String, Arc<Slot>>>,
}

/// One host's answer, and the turn its lookups take one at a time.
#[derive(Default)]
struct Slot {
    turn: tokio::sync::Mutex<()>,
    state: Mutex<Entry>,
}

#[derive(Default)]
struct Entry {
    answer: Option<Answer>,
    /// A connection to the answer's addresses failed, so the next one
    /// looks the host up again.
    expired: bool,
    /// Counts the lookups made, so a caller that waited its turn takes
    /// the outcome of one made meanwhile instead of making another.
    lookups: u64,
    /// Why the last lookup failed, when it did.
    failure: Option<String>,
}

struct Answer {
    addresses: Vec<IpAddr>,
    fetched: Instant,
}

/// A lookup that failed with no earlier answer recent enough to stand in.
#[derive(Debug)]
pub(crate) struct LookupFailed {
    host: String,
    reason: String,
}

impl std::fmt::Display for LookupFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "could not resolve {}: {}", self.host, self.reason)
    }
}

impl std::error::Error for LookupFailed {}

impl Resolver {
    pub(crate) fn new(lookup: Arc<dyn Lookup>) -> Self {
        Self {
            lookup,
            hosts: Mutex::default(),
        }
    }

    /// The addresses of `host`: the kept answer while it is fresh, else a
    /// new lookup's, else the kept answer while it may stand in.
    pub(crate) async fn resolve(&self, host: &str) -> Result<Vec<IpAddr>, LookupFailed> {
        let slot = self.slot(host);
        let started = {
            let entry = slot.entry();
            if let Some(addresses) = entry.fresh(Instant::now()) {
                return Ok(addresses);
            }
            entry.lookups
        };
        let _turn = slot.turn.lock().await;
        {
            let entry = slot.entry();
            if let Some(addresses) = entry.fresh(Instant::now()) {
                return Ok(addresses);
            }
            if entry.lookups != started {
                return entry.standing(host, Instant::now());
            }
        }
        let looked_up = self.lookup.lookup(host.to_owned()).await;
        slot.entry().record(host, looked_up, Instant::now())
    }

    /// Look `host` up again for its next new connection, since connecting
    /// to the addresses kept failed.
    pub(crate) fn expire(&self, host: &str) {
        let slot = self.hosts().get(&host.to_ascii_lowercase()).cloned();
        if let Some(slot) = slot {
            slot.entry().expired = true;
        }
    }

    fn slot(&self, host: &str) -> Arc<Slot> {
        let mut hosts = self.hosts();
        hosts.entry(host.to_ascii_lowercase()).or_default().clone()
    }

    fn hosts(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Slot>>> {
        self.hosts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Slot {
    fn entry(&self) -> std::sync::MutexGuard<'_, Entry> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Entry {
    /// The answer, while it stands without a new lookup at `now`.
    fn fresh(&self, now: Instant) -> Option<Vec<IpAddr>> {
        let answer = self.answer.as_ref()?;
        (!self.expired && now.duration_since(answer.fetched) < FRESH)
            .then(|| answer.addresses.clone())
    }

    /// The answer the last lookup leaves at `now`: the kept one, fresh or
    /// standing in for a failed lookup, or the failure.
    fn standing(&self, host: &str, now: Instant) -> Result<Vec<IpAddr>, LookupFailed> {
        match &self.answer {
            Some(answer) if now.duration_since(answer.fetched) < STALE => {
                Ok(answer.addresses.clone())
            }
            _ => Err(LookupFailed {
                host: host.to_owned(),
                reason: (self.failure.clone()).unwrap_or_else(|| "no addresses".into()),
            }),
        }
    }

    /// Keep what a lookup of `host` at `now` found, and return the answer
    /// it leaves.
    fn record(
        &mut self,
        host: &str,
        looked_up: io::Result<Vec<IpAddr>>,
        now: Instant,
    ) -> Result<Vec<IpAddr>, LookupFailed> {
        self.lookups += 1;
        match looked_up {
            Ok(addresses) if !addresses.is_empty() => {
                self.answer = Some(Answer {
                    addresses,
                    fetched: now,
                });
                self.expired = false;
                self.failure = None;
            }
            Ok(_) => self.failure = Some("the lookup found no addresses".into()),
            Err(error) => self.failure = Some(error.to_string()),
        }
        self.standing(host, now)
    }
}

/// The resolver as the client's connections reach it.
pub(crate) struct Shared(pub Arc<Resolver>);

impl Resolve for Shared {
    fn resolve(&self, name: Name) -> Resolving {
        let resolver = self.0.clone();
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addresses = resolver.resolve(&host).await?;
            let addresses = addresses.into_iter().map(|ip| SocketAddr::new(ip, 0));
            Ok(Box::new(addresses) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests;
