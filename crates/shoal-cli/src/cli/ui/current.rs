use anyhow::{Result, bail};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::entities::{Entity, Resolved};
use shoal_protocol::refusal::Reason;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Current, Kind, Position};

use super::current_directory;
use crate::cli::{context::Context, recent};

/// The space `selector` names, with `-` and the current space's selectors,
/// such as `.`, resolved to the space's ID; any other selector as given.
pub async fn named_space(ctx: &Context, selector: SpaceSelector) -> Result<SpaceSelector> {
    Ok(match selector {
        SpaceSelector::Previous => SpaceSelector::Id(recent::previous(ctx).await?),
        SpaceSelector::Current(current) => SpaceSelector::Id(current_space(ctx, current).await?),
        named => named,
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

async fn resolved(ctx: &Context, current: Current) -> Result<Resolved> {
    let directory = current_directory()?;
    crate::client::spaces::resolve_current(&ctx.paths, current, directory).await
}
