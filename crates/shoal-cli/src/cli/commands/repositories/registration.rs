//! Register repositories and offer registration to other commands.
use std::path::PathBuf;

use anyhow::Result;

use super::selection::absolute;
use crate::{
    cli::{
        args::repository::RepoAddArgs,
        context::{CommandContext, Context},
        leaf::LeafCommand,
        output::Palette,
        ui,
    },
    model::Repository,
    repository,
};

impl LeafCommand for RepoAddArgs {
    const PATH: &'static [&'static str] = &["repo", "add"];
    type Output = Repository;
}

pub(super) async fn add(
    ctx: &CommandContext<RepoAddArgs>,
    source: String,
    name: Option<String>,
    path: Option<PathBuf>,
    shared: bool,
) -> Result<i32> {
    let source = ui::repository_selector(source)?;
    let path = path.map(|path| absolute(ctx, path)).transpose()?;
    let repo = register(ctx, source, name, path, shared).await?;
    ctx.emit(
        &format!(
            "Registered {}",
            ui::repository_label(&repo, Palette::stdout(ctx.json))
        ),
        repo,
    )?;
    Ok(0)
}

async fn register(
    ctx: &Context,
    source: repository::Selector,
    name: Option<String>,
    path: Option<PathBuf>,
    shared: bool,
) -> Result<Repository> {
    ctx.progress(
        "Registering repository",
        crate::client::repositories::register(&ctx.paths, source, name, path, shared),
    )
    .await
}

pub(in crate::cli::commands) async fn offer_registration(
    ctx: &Context,
    source: &str,
) -> Result<Option<Repository>> {
    if !ui::offer(ctx, &format!("Register {source} with Shoal?"))? {
        return Ok(None);
    }
    let repo = register(
        ctx,
        ui::repository_selector(source.to_owned())?,
        None,
        None,
        false,
    )
    .await?;
    eprintln!(
        "Registered {}",
        ui::repository_label(&repo, Palette::stderr(ctx.json))
    );
    Ok(Some(repo))
}

/// Offer to register an explicit checkout or URL that matches no registered
/// repository, so the command can continue with the new registration. An
/// ID names a registered repository, so it is never offered.
pub(in crate::cli::commands) async fn offer_unregistered(
    ctx: &Context,
    selector: &repository::Selector,
) -> Result<Option<Repository>> {
    let id = matches!(selector, repository::Selector::Id(_));
    if !ctx.interactive() || id || !repository::registrable(selector.source()?) {
        return Ok(None);
    }
    let repos = crate::client::repositories::list(&ctx.paths).await?;
    match repository::select(&repos, selector).await {
        Err(error) if repository::NotRegistered::refused(&error) => {
            match offer_registration(ctx, selector.source()?).await? {
                Some(repo) => Ok(Some(repo)),
                None => Err(error),
            }
        }
        // Other selection failures surface where the selector is used.
        _ => Ok(None),
    }
}
