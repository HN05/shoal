//! Which standing upstream limit holds a queued agent: one of a key it
//! would send its requests as.
use std::collections::HashMap;

use shoal_core::proxy::Route as ProxyRoute;
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::{ServiceLimit, UpstreamAccount};

use super::standing::{Key, Route, Standing};
use crate::model::HeldBy;
use crate::time::UnixTime;

/// What a queued agent would send its requests as.
#[derive(Debug, Clone)]
pub struct Sends {
    /// The key of the last limit its restore's agent met.
    pub last: Option<Key>,
    /// The tool it starts.
    pub tool: Agent,
    /// The model it starts with, when it names one.
    pub model: Option<String>,
    /// How its tool's requests reach their upstream.
    pub route: ProxyRoute,
    /// The account its tool's proxy last reported.
    pub account: Option<UpstreamAccount>,
}

/// The limit of `standing` that holds an agent that `sends` its requests
/// as, with its key, if any: that of the restore's last key when it named a
/// model, and else that of its model through its tool's proxy. An agent
/// with no known model starts, and meets a limit itself.
pub fn holding<'a>(
    sends: &Sends,
    standing: &'a HashMap<Key, Standing>,
) -> Option<(&'a Key, &'a Standing)> {
    (standing.iter())
        .filter(|(key, _)| sends.would_send(key))
        .max_by_key(|(_, standing)| standing.met.until)
}

/// Whether a usage limit of `standing` holds an agent that `sends` its
/// requests as.
pub fn usage_limited(sends: &Sends, standing: &HashMap<Key, Standing>) -> bool {
    (standing.iter()).any(|(key, standing)| {
        standing.met.limit == ServiceLimit::Exhausted && sends.would_send(key)
    })
}

/// What a limit `standing` of `key` holds an agent back by, which a probe
/// tries again at `next_probe`, if any.
pub fn held_by(key: &Key, standing: &Standing, next_probe: Option<UnixTime>) -> HeldBy {
    HeldBy::UpstreamLimit {
        limit: standing.met.limit,
        until: standing.met.until,
        model: key.model.clone(),
        upstream: key.upstream().map(str::to_owned),
        reported_by: standing.by.clone(),
        next_probe,
    }
}

impl Sends {
    /// Whether the agent would send requests of `key`.
    fn would_send(&self, key: &Key) -> bool {
        match (&self.last, &self.model) {
            (Some(last), _) if last.model.is_some() => key == last,
            (_, Some(model)) => {
                (key.model.as_deref()).is_some_and(|requested| names_model(model, requested))
                    && self.routes_to(&key.route)
            }
            _ => false,
        }
    }

    /// Whether its requests go where `route` says through its tool's
    /// proxy. A keyed proxy whose account no report named yet goes to any
    /// account of its upstream.
    fn routes_to(&self, route: &Route) -> bool {
        match (&self.route, route) {
            (ProxyRoute::OwnLogin, Route::Tool(tool)) => *tool == self.tool,
            (ProxyRoute::Keyed { upstream }, Route::Account(account)) => {
                account.upstream == *upstream
                    && (self.account.as_ref()).is_none_or(|sent| sent == account)
            }
            _ => false,
        }
    }
}

/// Whether an agent launched with `launched`, as config or `--model` name
/// it, sends requests that name `requested`: the same name, or an alias
/// whose hyphen-separated parts run within it followed only by versions
/// and dates, parts that start with a digit, as `opus` names
/// `claude-opus-4-5`. A sibling such as `gpt-5.5-mini` is another model
/// than `gpt-5.5`, and a bracketed suffix, such as Claude Code's `[1m]`,
/// names no other model.
pub fn names_model(launched: &str, requested: &str) -> bool {
    let alias = launched.split('[').next().unwrap_or_default();
    if alias.is_empty() {
        return false;
    }
    let alias: Vec<_> = alias.split('-').collect();
    let named: Vec<_> = requested.split('-').collect();
    let Some(last_start) = named.len().checked_sub(alias.len()) else {
        return false;
    };
    (0..=last_start).any(|start| {
        let (run, rest) = named[start..].split_at(alias.len());
        run == alias.as_slice()
            && rest
                .iter()
                .all(|part| part.starts_with(|c: char| c.is_ascii_digit()))
    })
}

#[cfg(test)]
mod tests;
