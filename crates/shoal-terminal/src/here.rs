//! The place this process runs in, as its host names it, and what tells it
//! apart from a later place under the same ID. A process in a session nested
//! in another host's place runs in that place, with the session nested in it.
use anyhow::Result;

use super::{Host, hosts, named};
use crate::{
    env::{self, Environment},
    sessions::{HostName, Origin},
};

pub fn current_origin(env: &Environment) -> Option<Origin> {
    let (outer, nested) = places_here(env);
    nest(
        outer.map(|(_, origin)| origin),
        nested.map(|(_, origin)| origin),
    )
}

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

/// Whether the user closed the place whose session ends with this process,
/// which inherited `env`, as its host tells after a hangup.
pub async fn place_closed(env: &Environment) -> bool {
    let Some((host, place)) = innermost_place(env) else {
        return false;
    };
    match host.watches() {
        Some(watches) => watches.closed(&place, env).await,
        None => false,
    }
}

pub(super) fn nested_host(env: &Environment) -> Option<HostName> {
    env.var(env::NESTED_SESSION)?.parse().ok()
}

type Hosted = (&'static dyn Host, Origin);

/// The place whose session ends with this process: the session nested in
/// another host's place, else the place itself.
pub(super) fn innermost_place(env: &Environment) -> Option<Hosted> {
    let (outer, nested) = places_here(env);
    nested.or(outer)
}

fn places_here(env: &Environment) -> (Option<Hosted>, Option<Hosted>) {
    let nested = nested_host(env).map(named);
    let outer = hosts()
        .filter(|host| nested.is_none_or(|nested| nested.name() != host.name()))
        .find_map(|host| Some((host, origin_here(host, env)?)));
    let nested = nested.and_then(|host| Some((host, origin_here(host, env)?)));
    (outer, nested)
}

fn nest(outer: Option<Origin>, nested: Option<Origin>) -> Option<Origin> {
    match outer {
        Some(outer) => Some(Origin {
            nested: nested.map(Box::new),
            ..outer
        }),
        None => nested,
    }
}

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
