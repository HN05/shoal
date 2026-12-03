//! What work the daemon runs later, away from any terminal, such as a start
//! or a place watcher it restarts, needs from the place it comes from.
use std::collections::BTreeMap;

use super::{Host, Places, here::current_origin, hosts, named};
use crate::{
    env::{self, Environment},
    sessions::{HostName, Origin},
};

/// The variables of `host` that name the place the process that inherited
/// `env` runs in and choose its server, those set there, which a watcher of
/// the place that the daemon restarts runs with.
pub fn place_environment(host: HostName, env: &Environment) -> BTreeMap<String, String> {
    place_variable_names(host)
        .filter_map(|name| Some((name.to_owned(), env.var(name)?.to_owned())))
        .collect()
}

/// The variables of `host` that name a place and choose its server.
pub fn place_variable_names(host: HostName) -> impl Iterator<Item = &'static str> {
    (named(host).places().into_iter())
        .flat_map(|places| {
            places
                .place_variables()
                .iter()
                .chain(places.server_variables())
        })
        .copied()
}

/// What a start the daemon runs later for the process that inherited
/// `inherited` needs, without a terminal: the place it comes from, the
/// hosts' servers the process chooses, and the output setting.
pub fn start_environment(inherited: &Environment) -> BTreeMap<String, String> {
    let mut env = BTreeMap::from([env::output_setting(inherited)]);
    let origin = current_origin(inherited).and_then(|origin| serde_json::to_string(&origin).ok());
    if let Some(origin) = origin {
        env.insert(env::ORIGIN.to_owned(), origin);
    }
    env.extend(server_selection(|name| {
        inherited.var(name).map(ToOwned::to_owned)
    }));
    env
}

/// The variables of a start that comes from no terminal, such as one an
/// app queues through the protocol or the daemon queues for a stopped
/// agent: `origin`, where that agent ran, and every host's server unset, so
/// it opens there or, without one, in `terminal.default_host` whatever the
/// daemon's own environment names. Its output setting is that of
/// `inherited`, the environment of the process that queues it.
pub fn detached_start_environment(
    origin: Option<&Origin>,
    inherited: &Environment,
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::from([env::output_setting(inherited)]);
    let origin = origin
        .and_then(|origin| serde_json::to_string(origin).ok())
        .unwrap_or_else(|| NO_ORIGIN.to_owned());
    env.insert(env::ORIGIN.to_owned(), origin);
    env.extend(server_selection(|_| None));
    env
}

/// Give `command`, a worker that runs a start, the start's `env`: each
/// variable set, and each empty one unset, so the worker takes no value of
/// it from the process that starts it, and a host such as tmux, which reads
/// an empty variable as set, chooses its server as the start's terminal did.
pub fn apply_start_environment(
    command: &mut std::process::Command,
    env: &BTreeMap<String, String>,
) {
    for (name, value) in env {
        match value.is_empty() {
            true => command.env_remove(name),
            false => command.env(name, value),
        };
    }
}

/// The recorded origin of a start that comes from no place.
const NO_ORIGIN: &str = "null";

/// The variables that choose a host's server, with the values `var` gives
/// them, so a start queued outside the host's places opens its place on
/// that server. An unset one is empty, which the daemon leaves unset on the
/// start's worker, so its own value does not stand in for it.
fn server_selection(
    var: impl Fn(&str) -> Option<String>,
) -> impl Iterator<Item = (String, String)> {
    hosts()
        .filter_map(Host::places)
        .flat_map(Places::server_variables)
        .map(move |name| ((*name).to_owned(), var(name).unwrap_or_default()))
}

#[cfg(test)]
mod tests;
