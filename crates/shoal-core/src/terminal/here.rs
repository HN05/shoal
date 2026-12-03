//! The place this process runs in, as its host names it, and what tells it
//! apart from a later place under the same ID. A process in a session nested
//! in another host's place runs in that place, with the session nested in it.
use anyhow::Result;

use super::{Host, hosts, named};
use crate::{
    env::{self, Environment},
    sessions::{HostName, Origin},
};

/// The place the process that inherited `env` runs in, as the host serving
/// it names it.
pub fn current_origin(env: &Environment) -> Option<Origin> {
    let (outer, nested) = places_here(env);
    nest(
        outer.map(|(_, origin)| origin),
        nested.map(|(_, origin)| origin),
    )
}

/// The place of `host` the process that inherited `env` runs in, as `host`
/// names it, with what a later start needs to open a place beside it.
pub fn origin_here(host: &dyn Host, env: &Environment) -> Option<Origin> {
    host.places().and_then(|places| places.origin(env))
}

/// The place this process runs in, as [`current_origin`] names it, with what
/// tells it and its nested session apart from later ones under their IDs,
/// for the daemon's record of where an execution or chat runs. Without that,
/// a record left by a process that crashed would name a later place under
/// the ID. A host that cannot tell leaves it out, with a warning.
pub async fn current_place(env: &Environment) -> Option<Origin> {
    let (outer, nested) = places_here(env);
    let outer = match outer {
        Some((host, origin)) => Some(told_apart(host, origin, env).await),
        None => None,
    };
    let nested = match nested {
        Some((host, origin)) => Some(told_apart(host, origin, env).await),
        None => None,
    };
    nest(outer, nested)
}

/// The host whose session the process that inherited `env` runs in, nested
/// in a place of another host, as the launch that nested it says.
pub(super) fn nested_host(env: &Environment) -> Option<HostName> {
    env.var(env::NESTED_SESSION)?.parse().ok()
}

type Hosted = (&'static dyn Host, Origin);

/// The host and place the process that inherited `env` runs in, while no
/// session is nested in that place.
pub(super) fn own_place(env: &Environment) -> Option<Hosted> {
    match places_here(env) {
        (outer, None) => outer,
        (_, Some(_)) => None,
    }
}

/// The place the process that inherited `env` runs in, outside any session
/// nested in it, and that session.
fn places_here(env: &Environment) -> (Option<Hosted>, Option<Hosted>) {
    let nested = nested_host(env).map(named);
    let outer = hosts()
        .filter(|host| nested.is_none_or(|nested| nested.name() != host.name()))
        .find_map(|host| Some((host, origin_here(host, env)?)));
    let nested = nested.and_then(|host| Some((host, origin_here(host, env)?)));
    (outer, nested)
}

/// `outer` with `nested` nested in it, or `nested` alone when this process
/// names no place outside it.
fn nest(outer: Option<Origin>, nested: Option<Origin>) -> Option<Origin> {
    match outer {
        Some(outer) => Some(Origin {
            nested: nested.map(Box::new),
            ..outer
        }),
        None => nested,
    }
}

/// `place` of `host` with what tells it apart from a later place under its
/// ID, or as it is, with a warning, when the host cannot tell.
async fn told_apart(host: &dyn Host, place: Origin, env: &Environment) -> Origin {
    match with_instance(host, place.clone(), env).await {
        Ok(place) => place,
        Err(error) => {
            eprintln!(
                "warning: cannot tell this {} place apart: {error:#}",
                host.name()
            );
            place
        }
    }
}

/// `place` of `host` with what tells it apart from a later place under its
/// ID, for a host that reuses IDs, as the process that inherited `env`
/// reads it.
pub async fn with_instance(
    host: &dyn Host,
    mut place: Origin,
    env: &Environment,
) -> Result<Origin> {
    if let Some(watches) = host.watches() {
        place.instance = watches.place_instance(place.id(), env).await?;
    }
    Ok(place)
}

#[cfg(test)]
mod tests;
