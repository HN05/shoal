use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use shoal_time::UnixTime;

use crate::transport::{
    limits::{Limit, RateLimited, limit as reported_limit},
    response::{Headed, Response},
};

const REMEMBERED_READS: usize = 512;
const MAX_REMEMBERED_BYTES: usize = 1024 * 1024;
/// A refused login keeps the account from polling its host for others this
/// long. A token may be replaced meanwhile, so the account then tries again.
const REFUSAL_HOLD: Duration = Duration::from_secs(10 * 60);

use bodies::Body;
pub use turns::{Turn, Turns};

mod bodies;
mod turns;

#[derive(Clone, Default)]
pub struct Memory {
    state: Arc<Mutex<State>>,
    turns: Turns,
}

#[derive(Default)]
struct State {
    reads: HashMap<String, Read>,
    uses: u64,
    limits: HashMap<(String, Option<&'static str>), UnixTime>,
    refusals: HashMap<String, UnixTime>,
    logins: HashMap<String, String>,
}

struct Read {
    conditions: Vec<String>,
    body: Arc<Body>,
    used: u64,
}

pub(crate) struct Recalled {
    pub conditions: Vec<String>,
    body: Arc<Body>,
}

impl Recalled {
    /// The response's body, which stands once the forge confirms the read
    /// is unchanged.
    pub fn text(&self) -> Result<String> {
        self.body.text()
    }
}

impl Memory {
    pub(crate) fn check_limit(
        &self,
        host: &str,
        limit: Option<&'static str>,
        now: UnixTime,
    ) -> Result<(), RateLimited> {
        let mut state = self.lock();
        for limit in std::iter::once(None).chain(limit.map(Some)) {
            let key = (host.to_owned(), limit);
            match state.limits.get(&key) {
                Some(&until) if until > now => {
                    return Err(RateLimited {
                        host: host.to_owned(),
                        limit,
                        until,
                    });
                }
                Some(_) => {
                    state.limits.remove(&key);
                }
                None => {}
            }
        }
        Ok(())
    }

    pub(crate) fn observe_limit(
        &self,
        host: &str,
        limit: Option<&'static str>,
        response: &impl Headed,
        now: UnixTime,
    ) -> Result<(), RateLimited> {
        let Some(reported) = reported_limit(response, now) else {
            return Ok(());
        };
        let limit = match reported {
            Limit::Paused(_) => None,
            Limit::Refused(_) | Limit::Exhausted(_) => limit,
        };
        (self.lock().limits).insert((host.to_owned(), limit), reported.until());
        match reported {
            Limit::Paused(until) | Limit::Refused(until) => Err(RateLimited {
                host: host.to_owned(),
                limit,
                until,
            }),
            Limit::Exhausted(_) => Ok(()),
        }
    }

    pub(crate) fn observe_login(&self, host: &str, refused: bool, now: UnixTime) {
        let mut state = self.lock();
        match refused {
            true => state.refusals.insert(host.to_owned(), now),
            false => state.refusals.remove(host),
        };
    }

    pub(crate) fn login(&self, host: &str) -> Option<String> {
        self.lock().logins.get(host).cloned()
    }

    pub(crate) fn remember_login(&self, host: &str, login: &str) {
        (self.lock().logins).insert(host.to_owned(), login.to_owned());
    }

    pub(crate) fn reads_for_others(&self, host: &str, now: UnixTime) -> bool {
        let state = self.lock();
        let limited =
            (state.limits.get(&(host.to_owned(), None))).is_some_and(|until| *until > now);
        let refused = (state.refusals.get(host)).is_some_and(|at| now < *at + REFUSAL_HOLD);
        !limited && !refused
    }

    pub(crate) fn recall(&self, url: &str) -> Option<Recalled> {
        let mut state = self.lock();
        state.uses += 1;
        let used = state.uses;
        let read = state.reads.get_mut(url)?;
        read.used = used;
        Some(Recalled {
            conditions: read.conditions.clone(),
            body: read.body.clone(),
        })
    }

    /// `prefix` covers every page and query of an endpoint.
    pub(crate) fn forget_under(&self, prefix: &str) {
        (self.lock().reads).retain(|url, _| !url.starts_with(prefix));
    }

    pub(crate) fn remember(&self, url: &str, response: &Response) {
        let conditions = conditions(response);
        let kept = !conditions.is_empty() && response.body.len() <= MAX_REMEMBERED_BYTES;
        let body = kept.then(|| Body::compress(&response.body).ok()).flatten();
        let mut state = self.lock();
        let Some(body) = body else {
            state.reads.remove(url);
            return;
        };
        state.uses += 1;
        let used = state.uses;
        state.reads.insert(
            url.to_owned(),
            Read {
                conditions,
                body: Arc::new(body),
                used,
            },
        );
        if state.reads.len() > REMEMBERED_READS
            && let Some(oldest) = (state.reads.iter())
                .min_by_key(|(_, read)| read.used)
                .map(|(url, _)| url.clone())
        {
            state.reads.remove(&oldest);
        }
    }
}

impl Memory {
    pub fn taking(turns: Turns) -> Self {
        Self {
            state: Default::default(),
            turns,
        }
    }

    pub fn turns(&self) -> &Turns {
        &self.turns
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn conditions(response: &Response) -> Vec<String> {
    [
        ("etag", "If-None-Match"),
        ("last-modified", "If-Modified-Since"),
    ]
    .into_iter()
    .filter_map(|(validator, condition)| {
        response
            .header(validator)
            .filter(|value| !value.contains(['\r', '\n']))
            .map(|value| format!("{condition}: {value}"))
    })
    .collect()
}

#[cfg(test)]
mod tests;
