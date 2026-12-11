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

const FRESH: Duration = Duration::from_secs(5 * 60);
const STALE: Duration = Duration::from_secs(60 * 60);

pub trait Lookup: Send + Sync + 'static {
    fn lookup(&self, host: String) -> BoxFuture<'static, io::Result<Vec<IpAddr>>>;
}

pub struct SystemLookup;

impl Lookup for SystemLookup {
    fn lookup(&self, host: String) -> BoxFuture<'static, io::Result<Vec<IpAddr>>> {
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((host.as_str(), 0)).await?;
            Ok(addresses.map(|address| address.ip()).collect())
        })
    }
}

pub(crate) struct Resolver {
    lookup: Arc<dyn Lookup>,
    hosts: Mutex<HashMap<String, Arc<Slot>>>,
}

#[derive(Default)]
struct Slot {
    turn: tokio::sync::Mutex<()>,
    state: Mutex<Entry>,
}

#[derive(Default)]
struct Entry {
    answer: Option<Answer>,
    expired: bool,
    /// Counts the lookups made, so a caller that waited its turn takes
    /// the outcome of one made meanwhile instead of making another.
    lookups: u64,
    failure: Option<String>,
}

struct Answer {
    addresses: Vec<IpAddr>,
    fetched: Instant,
}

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
    fn fresh(&self, now: Instant) -> Option<Vec<IpAddr>> {
        let answer = self.answer.as_ref()?;
        (!self.expired && now.duration_since(answer.fetched) < FRESH)
            .then(|| answer.addresses.clone())
    }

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
