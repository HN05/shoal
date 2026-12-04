//! Demos in the places of the first host that keeps them.
use std::ffi::OsString;

use anyhow::{Context as _, Result};

use super::Caller;
use crate::places::groups;
use crate::{
    config::Effective,
    env::{self, Environment},
    model::Workspace,
    sessions::Origin,
    terminal::{Demo, DemoWorker, Demos, Elsewhere, Host, Nested, named, names_places, place_env},
};
use shoal_protocol::demos::Launch;

/// Start a demo of `workspace` in the first host that runs queued starts
/// from `origin` and keeps demos, failing with the last host's reason when
/// none does. `worker` gives the demo worker's argv for the place it runs
/// in, which this returns.
pub async fn start_demo(
    caller: Caller<'_>,
    settings: &Effective,
    workspace: &Workspace,
    origin: Option<&Origin>,
    name: &str,
    launch: &str,
    worker: &DemoWorker<'_>,
) -> Result<Origin> {
    let repo = groups::Repo::Id(workspace.repository_id().as_str());
    let env = place_env(caller.paths, caller.env)?;
    groups::first_queued(
        caller,
        settings,
        origin,
        &repo,
        &workspace.path,
        async |host, group| {
            let Some(demos) = host.host.demos() else {
                return Ok(None);
            };
            host.host.ensure_installed(caller.env)?;
            let demo = Demo {
                launch,
                state: &caller.paths.state,
                origin: group,
                workspace: &workspace.id,
                cwd: &workspace.path,
                label: &demo_label(host.host, workspace, name),
                env: &env,
                inherited: caller.env,
                worker,
            };
            match host.nesting() {
                Some(nesting) => start_nested(demos, nesting, &demo).await.map(Some),
                None => demos.start_demo(&demo).await.map(Some),
            }
        },
    )
    .await?
    .context(NO_DEMO_HOST)
}

/// Start `demo` through `demos` in a session of `nesting` nested in the
/// place `demos` opens for it, returning that place with the session.
async fn start_nested(demos: &dyn Demos, nesting: &dyn Host, demo: &Demo<'_>) -> Result<Origin> {
    let nested = nesting
        .nests()
        .with_context(|| format!("{} runs no nested demos", nesting.name()))?
        .nest_demo(demo)
        .await?;
    let marked = (env::NESTED_SESSION, nesting.name().to_string());
    let env = [demo.env, &[marked]].concat();
    let worker = nested_worker(demo.worker, &nested);
    let demo = Demo {
        env: &env,
        worker: &worker,
        ..*demo
    };
    demos.start_demo(&demo).await
}

/// `worker` run in the session `nested`, which nests in the place it runs
/// in, and records that session nested in the place.
fn nested_worker<'a>(
    worker: &'a DemoWorker<'a>,
    nested: &'a Nested,
) -> impl Fn(&Origin) -> Result<Vec<OsString>> + Send + Sync + 'a {
    move |place| {
        let place = Origin {
            nested: Some(Box::new(nested.session.clone())),
            ..place.clone()
        };
        Ok([nested.command.clone(), worker(&place)?].concat())
    }
}

const NO_DEMO_HOST: &str = "no terminal host can start demos";

/// What the place `host` opens for demo `name` of `workspace` is called:
/// readable where the host shows names, otherwise an identifier.
fn demo_label(host: &dyn Host, workspace: &Workspace, name: &str) -> String {
    if names_places(host) {
        format!("{} demo {name}", workspace.name)
    } else {
        format!("{}-{name}", workspace.directory_name())
    }
}

/// Show the demo `launch` describes in the terminal of the process that
/// inherited `env`. Where the place's host does not serve that terminal, or
/// the place no longer shows the demo, show the session it runs in nested
/// instead.
pub async fn open_demo(launch: &Launch, env: &Environment) -> Result<()> {
    let place = crate::terminal::shown_here(&launch.origin, env).await;
    named(place.host)
        .places()
        .with_context(|| format!("{} cannot show demos", place.host))?
        .show(place, "the demo", env)
        .await
}

/// Type `keys` into the demo `launch` describes, where it runs as
/// [`demo_screen`] reads it.
pub async fn send_demo_keys(launch: &Launch, keys: &str) -> Result<()> {
    let place = launch.origin.clone().into_typed();
    named(place.host)
        .types()
        .with_context(|| format!("{} cannot type into demos", place.host))?
        .send_keys(&place, keys)
        .await
}

/// `shoal internal show-demo`, the demo's machine's side of opening a
/// terminal demo from another machine, run by the daemon on a terminal it
/// made for that user here: show the demo `name`, which runs in `place`, on
/// this terminal, as the place's host shows a place there; `machine` names
/// this one, and `app` is the label that user's app for the host reports,
/// if any. This process, which inherited `env`, runs on that terminal.
pub async fn show_for_viewer(
    (name, place): (&str, &Origin),
    machine: &str,
    app: Option<&str>,
    env: &Environment,
) -> Result<i32> {
    let viewer = Elsewhere { machine, app, env };
    crate::terminal::show_place_elsewhere(place, &format!("demo {name}"), &viewer).await?;
    Ok(0)
}

#[cfg(test)]
mod tests;
