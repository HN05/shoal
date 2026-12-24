use std::ffi::OsString;

use anyhow::{Context as _, Result};

use super::{
    current_origin, enabled_host, groups,
    opening::{rerun_in_host, rerun_places},
};
use crate::{
    config::Effective,
    env::{self, Environment},
    paths::Paths,
    sessions::Origin,
};

pub const NO_QUEUED_HOST: &str = "no terminal host can start queued agents";

pub fn ensure_background(settings: &Effective, env: &Environment) -> Result<()> {
    ensure_background_near(settings, current_origin(env).as_ref(), env)
}

pub fn ensure_queued_background(
    settings: &Effective,
    queued: &std::collections::BTreeMap<String, String>,
    env: &Environment,
) -> Result<()> {
    let origin = match queued.get(env::ORIGIN) {
        Some(recorded) => recorded_origin(recorded)?,
        None => None,
    };
    ensure_background_near(settings, origin.as_ref(), env)
}

fn ensure_background_near(
    settings: &Effective,
    origin: Option<&Origin>,
    env: &Environment,
) -> Result<()> {
    groups::first_queued_host(settings, origin)
        .context(NO_QUEUED_HOST)?
        .host
        .ensure_installed(env)
}

/// The place a start the daemon runs for this worker, which inherited
/// `env`, comes from: the one recorded with it, or for a start recorded
/// before origins, the place its host's variables name.
pub fn queued_origin(env: &Environment) -> Result<Option<Origin>> {
    match env.var(env::ORIGIN) {
        Some(origin) => recorded_origin(origin),
        None => Ok(current_origin(env)),
    }
}

fn recorded_origin(recorded: &str) -> Result<Option<Origin>> {
    serde_json::from_str(recorded).context("invalid queued start origin")
}

/// Run Shoal with `args`, which restore an agent that stopped in `stopped`,
/// for the daemon's worker, which has no terminal: in the session nested
/// there that waits for it, else in that place, through the host that
/// recorded it, when it is open and back at its prompt. Returns the place it
/// ran in.
pub async fn rerun_where_stopped<'a>(
    (paths, env): (&Paths, &Environment),
    settings: &Effective,
    stopped: Option<&'a Origin>,
    args: &[OsString],
) -> Result<Option<&'a Origin>> {
    for place in rerun_places(stopped, env) {
        if let Some(host) = enabled_host(settings, place.host)
            && rerun_in_host((paths, env), host, place, args).await?
        {
            return Ok(Some(place));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests;
