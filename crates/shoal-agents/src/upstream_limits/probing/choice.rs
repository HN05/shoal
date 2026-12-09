//! Which kept request each key's probe sends, and which probes are due:
//! for each key whose limit holds a queued restore, the request kept by
//! the first such restore in queue order.
use std::collections::HashMap;

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::executions::LimitKey;

use crate::time::UnixTime;
use crate::upstream_limits::QueuedSender;
use crate::upstream_limits::standing::{Key, Limits, Route};

/// A probe a pass chose: the key it tries, the execution whose kept
/// request it sends, and the key that execution's proxy sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub key: Key,
    pub execution: ExecutionId,
    pub proxy_key: shoal_core::value::Value,
}

/// The restores of `senders`, in their order, that a limit standing at
/// `now` holds, each with that limit's key: only a limit of a proxy that
/// sends its own key, whose key the restore's tool's proxy names.
pub fn held_restores(limits: &Limits, senders: &[QueuedSender], now: UnixTime) -> Vec<Chosen> {
    let standing = limits.standing(now);
    (senders.iter())
        .filter_map(|queued| {
            let sends = crate::upstream_limits::sends(limits, queued);
            let (key, _) = crate::upstream_limits::holds::holding(&sends, &standing)?;
            let account = matches!(key.route, Route::Account(_));
            Some(Chosen {
                key: key.clone(),
                execution: queued.execution.clone().filter(|_| account)?,
                proxy_key: queued.key.clone()?,
            })
        })
        .collect()
}

/// The first of `candidates`, in their order, for each key, whose
/// execution `kept` says kept a request of that key.
pub fn first_kept(
    candidates: Vec<Chosen>,
    kept: impl Fn(&ExecutionId, &LimitKey) -> bool,
) -> Vec<Chosen> {
    let mut chosen: HashMap<Key, Chosen> = HashMap::new();
    for candidate in candidates {
        let Some(key) = candidate.key.limit_key() else {
            continue;
        };
        if !chosen.contains_key(&candidate.key) && kept(&candidate.execution, &key) {
            chosen.insert(candidate.key.clone(), candidate);
        }
    }
    chosen.into_values().collect()
}

/// Those of `chosen` whose probe is due at `now`, by what `limits` know of
/// their keys' limits and attempts.
pub fn due(limits: &Limits, chosen: Vec<Chosen>, now: UnixTime) -> Vec<Chosen> {
    let standing = limits.standing(now);
    (chosen.into_iter())
        .filter(|chosen| {
            (standing.get(&chosen.key))
                .and_then(|standing| limits.next_probe(&chosen.key, &standing.met))
                .is_some_and(|next| next <= now)
        })
        .collect()
}

#[cfg(test)]
mod tests;
