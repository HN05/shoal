use std::{ffi::OsString, path::Path};

use anyhow::{Context as _, Result};

use super::{Beside, Configured, Elsewhere, Host, Places, Start, current_origin, named};
use crate::{
    env::{self, Environment},
    paths::Paths,
    sessions::Origin,
};

/// Show `place`, which `host` opened focused, in the terminal of the
/// process that inherited `env` when the host does not serve it; a terminal
/// it serves shows its focused place.
pub(crate) async fn show_opened(
    host: &Configured,
    places: &dyn Places,
    (place, name): (&Origin, &str),
    env: &Environment,
) -> Result<()> {
    if host.serves(env) {
        return Ok(());
    }
    places.show(place, name, env).await
}

/// Bring `place`, one a host opened, called `name`, before `viewer`, a user
/// on another machine whose terminal is the one Shoal made here for this
/// process, as its host shows a place there, or the session nested in it
/// where the viewer has no app for that host.
pub async fn show_place_elsewhere(
    place: &Origin,
    name: &str,
    viewer: &Elsewhere<'_>,
) -> Result<()> {
    let place = super::shown_elsewhere(place, viewer).await;
    let places = named(place.host).places().with_context(|| {
        format!(
            "{name} runs in {} on machine {}, which shows no places elsewhere; open it there",
            place.host, viewer.machine
        )
    })?;
    places.show_elsewhere(place, name, viewer).await
}

/// The variables a command in a new place needs from this process, which
/// inherited `env`: its output setting, which agents there inherit, and its
/// home and config location, whatever the environment the host starts
/// places in.
pub fn place_env(paths: &Paths, env: &Environment) -> Result<Vec<(&'static str, String)>> {
    let config = crate::config::Config::path(paths);
    let config_home = config
        .parent()
        .and_then(Path::parent)
        .context("config has no parent")?;
    Ok(vec![
        (env::OUTPUT, env::output_setting(env).1),
        ("HOME", paths.home.display().to_string()),
        ("XDG_CONFIG_HOME", config_home.display().to_string()),
    ])
}

/// The variables a chat in a place Shoal opens for it needs: those of
/// [`place_env`], and the mark that tells the chat the place is its own,
/// which it records so its removal closes the place.
pub fn chat_place_env(
    paths: &Paths,
    inherited: &Environment,
) -> Result<Vec<(&'static str, String)>> {
    let mut env = place_env(paths, inherited)?;
    env.push((env::OPENED_CHAT_PLACE, "1".to_owned()));
    Ok(env)
}

pub fn shoal_command(paths: &Paths, args: &[OsString]) -> Result<Vec<OsString>> {
    let mut argv = crate::workers::shoal_argv(paths)?;
    argv.extend_from_slice(args);
    Ok(argv)
}

/// Run Shoal with `args` at `place`, through `host`, which keeps it, as a
/// rerun types there; whether it ran.
pub(crate) async fn rerun_in_host(
    (paths, env): (&Paths, &Environment),
    host: &dyn Host,
    place: &Origin,
    args: &[OsString],
) -> Result<bool> {
    let Some(places) = host.places() else {
        return Ok(false);
    };
    let argv = shoal_command(paths, args)?;
    let place_env = place_env(paths, env)?;
    places
        .run_in_place(&paths.state, place, &argv, &place_env, env)
        .await
}

/// The places to rerun an agent that stopped at `stopped` in, in order: the
/// session nested there, which outlives the agent only to wait for its
/// rerun, then the place itself. None where the process that inherited `env`
/// runs, which is never reused.
pub(super) fn rerun_places<'a>(stopped: Option<&'a Origin>, env: &Environment) -> Vec<&'a Origin> {
    let here = current_origin(env).and_then(|origin| origin.place);
    let reusable = stopped.filter(|origin| origin.place.is_some() && origin.place != here);
    reusable
        .into_iter()
        .flat_map(|place| place.nested.as_deref().into_iter().chain([place]))
        .collect()
}

pub async fn open_in_background(
    (paths, inherited): (&Paths, &Environment),
    places: &dyn Places,
    beside: Beside<'_>,
    (cwd, label): (&Path, &str),
    argv: &[OsString],
    env: &[(&str, String)],
) -> Result<()> {
    let start = Start {
        state: &paths.state,
        origin: beside.origin,
        cwd,
        label,
        focus: false,
        split: beside.split,
        argv,
        env,
        nested_in: None,
        inherited,
    };
    places.open(&start).await.map(drop)
}

#[cfg(test)]
mod tests;
