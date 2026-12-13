use anyhow::{Result, bail};
use shoal_forge_types::items::reference::{ItemInput, ItemRef};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::entities::{Entity, Resolved};
use shoal_protocol::launches::{Launch, SpaceChoice, StartTarget};
use shoal_protocol::refusal::Reason;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Current, Kind, Position, Selector};

use super::current_directory;
use crate::cli::{args::ItemArg, context::Context, recent};

impl ItemArg {
    pub async fn resolve(self, ctx: &Context) -> Result<ItemInput> {
        match self {
            Self::Named(input) => Ok(input),
            Self::CurrentPr => Ok(ItemInput::Url(current_item(ctx, Current::Pr).await?)),
        }
    }
}

pub async fn named_item(ctx: &Context, arg: Option<ItemArg>) -> Result<Option<ItemInput>> {
    match arg {
        Some(arg) => Ok(Some(arg.resolve(ctx).await?)),
        None => Ok(None),
    }
}

pub async fn named_items(ctx: &Context, args: Vec<ItemArg>) -> Result<Vec<ItemInput>> {
    let mut items = Vec::with_capacity(args.len());
    for arg in args {
        items.push(arg.resolve(ctx).await?);
    }
    Ok(items)
}

/// The space `selector` names, with `-` and the current space's selectors,
/// such as `.`, resolved to the space's ID; any other selector as given.
pub async fn named_space(ctx: &Context, selector: SpaceSelector) -> Result<SpaceSelector> {
    Ok(match selector {
        SpaceSelector::Previous => SpaceSelector::Id(recent::previous(ctx).await?),
        SpaceSelector::Current(current) => SpaceSelector::Id(current_space(ctx, current).await?),
        named => named,
    })
}

/// `selector`, with the current space's selectors, such as `.`, resolved
/// to the space's ID, for a request that takes a space the CLI otherwise
/// passes on as given.
pub async fn named_current(ctx: &Context, selector: SpaceSelector) -> Result<SpaceSelector> {
    Ok(match selector {
        SpaceSelector::Current(current) => SpaceSelector::Id(current_space(ctx, current).await?),
        named => named,
    })
}

/// Each of `selectors`, as [`named_current`] resolves it.
pub async fn named_currents(
    ctx: &Context,
    selectors: Vec<SpaceSelector>,
) -> Result<Vec<SpaceSelector>> {
    let mut named = Vec::with_capacity(selectors.len());
    for selector in selectors {
        named.push(named_current(ctx, selector).await?);
    }
    Ok(named)
}

/// `launch` with each current entity its spaces, repository and base name
/// resolved, since the daemon settles a launch from what it names.
pub async fn launch_named(ctx: &Context, launch: &mut Launch) -> Result<()> {
    if let Some(parent) = launch.parent.take() {
        launch.parent = Some(named_current(ctx, parent).await?);
    }
    let choices = [
        &mut launch.copy,
        &mut launch.in_workspace,
        &mut launch.fork_from,
    ];
    for choice in choices.into_iter().flatten() {
        if let SpaceChoice::Space(space) = choice {
            *space = named_current(ctx, space.clone()).await?;
        }
    }
    launch.reads = named_currents(ctx, std::mem::take(&mut launch.reads)).await?;
    if let Some(repository) = launch.repository.take() {
        launch.repository = Some(current_repository(ctx, repository).await?);
    }
    if let Some(target) = launch.target.take() {
        launch.target = Some(named_start_target(ctx, target).await?);
    }
    launch.base = current_space_text(ctx, launch.base.take()).await?;
    Ok(())
}

pub async fn named_start_target(ctx: &Context, target: StartTarget) -> Result<StartTarget> {
    let StartTarget::Repository(text) = target else {
        return Ok(target);
    };
    match Current::parse(&text) {
        Some(Ok(Current::Pr)) => Ok(StartTarget::Pull(current_item(ctx, Current::Pr).await?)),
        _ => Ok(StartTarget::Repository(
            current_repository(ctx, text).await?,
        )),
    }
}

pub async fn current_space_text(ctx: &Context, text: Option<String>) -> Result<Option<String>> {
    let Some(text) = text else {
        return Ok(None);
    };
    Ok(Some(match SpaceSelector::POSITION.parse_current(&text) {
        Some(current) => current_space(ctx, current?).await?.to_string(),
        None => text,
    }))
}

/// `repository`, by the ID of the current repository where it names it,
/// such as `r.`.
pub async fn current_repository(ctx: &Context, repository: String) -> Result<String> {
    Ok(match Current::parse(&repository) {
        Some(_) => named_repository(ctx, repository).await?.value().to_owned(),
        None => repository,
    })
}

/// The space `current` names, as the daemon resolves it from this
/// process's scope and working directory.
pub async fn current_space(ctx: &Context, current: Current) -> Result<SpaceId> {
    let resolved = resolved(ctx, current).await?;
    match resolved.entity {
        Entity::Space { id, .. } => Ok(id),
        _ => bail!(
            "`{current}` names {} here, where a space belongs: name one, such as s12",
            resolved.selector
        ),
    }
}

/// The registered repository `value` names: the current one for `r.` or
/// `.`, as the daemon resolves it, else the repository its name, number or
/// path selects, as [`super::repository_selector`] reads it.
pub async fn named_repository(ctx: &Context, value: String) -> Result<crate::repository::Selector> {
    const REPOSITORY: Position = Position::of(&[Kind::Repository]);
    let Some(current) = REPOSITORY.parse_current(&value) else {
        return super::repository_selector(value);
    };
    let current = current?;
    let resolved = resolved(ctx, current).await?;
    match resolved.entity {
        Entity::Repository { id, .. } => Ok(crate::repository::Selector::Id(id)),
        _ => bail!(
            "`{current}` names {} here, where a repository belongs: say r.",
            resolved.selector
        ),
    }
}

/// The repository a scoped caller's own space is in; none for the user,
/// whose terminal never selects one by its directory, or for a space
/// without one.
pub async fn own_repository(ctx: &Context) -> Result<Option<RepositoryId>> {
    if !ctx.paths.is_scoped() {
        return Ok(None);
    }
    match resolved(ctx, Current::Repository).await {
        Ok(Resolved {
            entity: Entity::Repository { id, .. },
            ..
        }) => Ok(Some(id)),
        Ok(_) => Ok(None),
        Err(error) if Reason::of(&error) == Some(Reason::NotFound) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The issue, PR or CI run `current` names, such as the current space's
/// PR for `pr.`, as the daemon resolves it.
pub async fn current_item(ctx: &Context, current: Current) -> Result<ItemRef> {
    let resolved = resolved(ctx, current).await?;
    match resolved.entity {
        Entity::Item { url } => Ok(url),
        _ => bail!(
            "`{current}` names {}, which is no issue, PR or CI run",
            resolved.selector
        ),
    }
}

/// The whole selector of the entity `current` names, as the daemon
/// resolves it. The daemon names an item of the current repository without
/// it, which a request sent without a space could not tell, so the
/// repository resolves too.
pub async fn current_selector(ctx: &Context, current: Current) -> Result<Selector> {
    let selector = resolved(ctx, current).await?.selector;
    in_current_repository(ctx, selector).await
}

/// `selector` with an issue, PR or CI run that names no repository in the
/// one the current directory is in.
pub async fn in_current_repository(ctx: &Context, mut selector: Selector) -> Result<Selector> {
    if let Selector::Pr(item) | Selector::Issue(item) | Selector::Ci(item) = &mut selector
        && item.repository.is_none()
    {
        item.repository = match resolved(ctx, Current::Repository).await?.selector {
            Selector::Repository(number) => Some(number),
            _ => None,
        };
    }
    Ok(selector)
}

async fn resolved(ctx: &Context, current: Current) -> Result<Resolved> {
    let directory = current_directory()?;
    crate::client::spaces::resolve_current(&ctx.paths, current, directory).await
}
