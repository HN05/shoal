use std::ffi::OsString;

use anyhow::{Context as _, Result};

use super::PlacePlan;
use crate::{
    env::{self, Environment},
    model::Space,
    paths::Paths,
    sessions::Origin,
    terminal::{Beside, Configured, Host, Places, Start, names_places, place_env, show_opened},
};

pub async fn open_place(
    (paths, env): (&Paths, &Environment),
    host: &Configured,
    places: &dyn Places,
    beside: Beside<'_>,
    plan: &PlacePlan,
    space: &Space,
    focus: bool,
) -> Result<Origin> {
    let worker = place_worker(paths, host, focus)?;
    let directive = places
        .places_keep_shells()
        .then(ShellDirective::create)
        .transpose()?;
    // A new workspace's worktree may not exist yet.
    let home = Some(space.workdir.path()).filter(|path| path.is_dir());
    let cwd = home.map_or_else(std::env::current_dir, |home| Ok(home.to_owned()))?;
    let start = Start {
        state: &paths.state,
        origin: beside.origin,
        cwd: &cwd,
        label: &place_label(host.host, plan, space),
        focus,
        split: beside.split,
        argv: &worker,
        env: &plan_env((paths, env), plan, directive.as_ref())?,
        nested_in: None,
        inherited: env,
    };
    let place = places.open(&start).await?;
    if let Some(directive) = directive {
        directive.hand_over()?;
    }
    if start.focus {
        show_opened(host, places, (&place, start.label), env).await?;
    }
    Ok(place)
}

fn place_worker(paths: &Paths, host: &Configured, focused: bool) -> Result<Vec<OsString>> {
    crate::workers::internal_command(
        paths,
        false,
        crate::workers::Worker::Place {
            host: Some(host.host.name()),
            close_when_done: host.closes_when_done,
            focused,
        },
    )
}

fn place_label(host: &dyn Host, plan: &PlacePlan, space: &Space) -> String {
    if names_places(host) {
        plan.label(space)
    } else {
        space.name.to_string()
    }
}

fn plan_env(
    (paths, inherited): (&Paths, &Environment),
    plan: &PlacePlan,
    directive: Option<&ShellDirective>,
) -> Result<Vec<(&'static str, String)>> {
    let mut env = place_env(paths, inherited)?;
    env.push((env::PLACE_PLAN, serde_json::to_string(plan)?));
    if let Some(directive) = directive {
        env.push((env::SHELL_DIRECTIVE, directive.path()));
    }
    Ok(env)
}

/// Shoal removes the directive until the place runs its worker; then the
/// shell removes it at its next prompt, or the watcher when it closes the
/// place.
struct ShellDirective(tempfile::TempPath);

impl ShellDirective {
    fn create() -> Result<Self> {
        let file = tempfile::Builder::new()
            .prefix("shoal-cd.")
            .tempfile()
            .context("create the place's shell directive")?;
        Ok(Self(file.into_temp_path()))
    }

    fn path(&self) -> String {
        self.0.display().to_string()
    }

    fn hand_over(self) -> Result<()> {
        self.0.keep().context("keep the place's shell directive")?;
        Ok(())
    }
}
