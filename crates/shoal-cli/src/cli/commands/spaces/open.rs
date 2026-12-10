use crate::cli::args::space_arg::SpaceArg;
use crate::cli::ui::Acting;
use crate::cli::{
    args::space::OpenArgs,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::Text;
use std::ffi::OsString;

use anyhow::{Context as _, Result, ensure};

use crate::{
    cli::{
        agents,
        args::space::DesktopApp,
        context::Context,
        ui::{self, Fallback},
    },
    model::{Repository, Space},
    protocol::ConfigTarget,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

/// The app it opens prints nothing here.
impl LeafCommand for OpenArgs {
    const PATH: &'static [&'static str] = &["open"];
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

pub(in crate::cli::commands) async fn open(
    ctx: &Context,
    space: Option<SpaceArg>,
    name: Option<DesktopApp>,
    args: Vec<OsString>,
) -> Result<i32> {
    // A named app that cannot open is refused before a space is picked.
    if let Some(name) = name {
        shoal_workers::launch::ensure_opens(agents::app(name), &args)?;
    }
    let space = ui::maybe_space_of(ctx, space).await?;
    let selector = ui::select_space(
        ctx,
        space,
        // The app the space opens in runs on this machine.
        Fallback::CurrentDirectory(&opening()),
    )
    .await?;
    let space = crate::client::spaces::enter(selector)
        .send(&ctx.paths)
        .await?;
    let app = agents::app(match name {
        Some(name) => name,
        None => default_app(ctx, &space.id).await?,
    });
    shoal_workers::launch::ensure_opens(app, &args)?;
    let repository = repository(ctx, &space).await?;
    shoal_workers::launch::hand_off(ctx.caller(), &space, repository.as_ref(), app, args).await
}

async fn repository(ctx: &Context, space: &Space) -> Result<Option<Repository>> {
    let Some(id) = space.repository_id() else {
        return Ok(None);
    };
    let repositories = crate::client::repositories::list(&ctx.paths).await?;
    let repository = (repositories.into_iter())
        .find(|repository| repository.id == *id)
        .with_context(|| format!("the repository of space {} is missing", space.label()))?;
    Ok(Some(repository))
}

async fn default_app(ctx: &Context, id: &SpaceId) -> Result<DesktopApp> {
    let target = ConfigTarget::Space(SpaceSelector::id(id));
    let settings = shoal_workers::settings::of(&ctx.paths, target).await?;
    match settings.app.default {
        Some(name) => Ok(name),
        None => choose(ctx),
    }
}

fn choose(ctx: &Context) -> Result<DesktopApp> {
    let search_path = crate::env::inherited_path();
    let installed: Vec<_> = (DesktopApp::ALL.iter().copied())
        .filter(|name| agents::app(*name).available(search_path))
        .map(|name| (name, name.as_str()))
        .collect();
    match installed[..] {
        [] => {
            anyhow::bail!("no desktop app is installed; install the Claude, Codex or T3 Code app")
        }
        [(only, _)] => Ok(only),
        _ => {
            ensure!(
                ctx.interactive(),
                "several desktop apps are installed; choose one with --app"
            );
            ui::pick_choice(ctx, "App> ", &installed)
        }
    }
}

pub(in crate::cli::commands) fn opening() -> Acting {
    Acting::here(crate::client::spaces::enter)
}
