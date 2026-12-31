//! The selectors of what the client's working directory is in, such as `.`
//! for its space, resolved from that directory as the CLI resolves them
//! before a request names the space.
use shoal_client::{blockers, connection::Daemon, named_items, spaces};
use shoal_protocol::{
    entities::{Entity, Resolved},
    forge::{
        IssueInput,
        items::{
            link::LinkKind,
            reference::{ItemInput, ItemRef},
        },
    },
    progress::{Blocker, NamedBlocker},
    protocol::{ErrorCode, ItemContext, RemoteError},
    references::WrittenIn,
    space_names::SpaceSelector,
};
use shoal_selectors::{Current, RepositoryItem, Selector};

use crate::{
    failures::{Refused, SessionCode},
    session::Context,
};

mod targets;
mod views;

pub(crate) use targets::{pr_place, repo_target, repository_place, repository_selector};
pub(crate) use views::view_place;

/// What `current` names from the client's working directory and scope.
pub(crate) async fn resolved<D: Daemon>(
    context: &Context<D>,
    current: Current,
) -> anyhow::Result<Resolved> {
    let directory = context.directory().map(ToOwned::to_owned);
    spaces::resolve_current(&context.daemon, current, directory).await
}

/// Where a text the client sends was written: in its working directory,
/// whose workspace its references resolve in.
pub(crate) fn written_in<D: Daemon>(context: &Context<D>) -> WrittenIn {
    WrittenIn::Here(context.directory().map(ToOwned::to_owned))
}

/// `selector`, with `.` and the other selectors of the current space
/// resolved to the space's ID.
pub(crate) async fn space<D: Daemon>(
    context: &Context<D>,
    selector: SpaceSelector,
) -> anyhow::Result<SpaceSelector> {
    match selector {
        SpaceSelector::Current(current) => {
            let resolved = resolved(context, current).await?;
            match resolved.entity {
                Entity::Space { id, .. } => Ok(SpaceSelector::Id(id)),
                _ => Err(invalid(format!(
                    "`{current}` names {} here, where a space belongs: name one, such as s12",
                    resolved.selector
                ))),
            }
        }
        SpaceSelector::Previous => Err(invalid(
            "`-` names the CLI's previous space, which a session has none of: name the \
             space, such as s12"
                .to_owned(),
        )),
        named => Ok(named),
    }
}

/// [`space`] of `selector`, when given.
pub(crate) async fn optional_space<D: Daemon>(
    context: &Context<D>,
    selector: Option<SpaceSelector>,
) -> anyhow::Result<Option<SpaceSelector>> {
    match selector {
        Some(selector) => Ok(Some(space(context, selector).await?)),
        None => Ok(None),
    }
}

pub(crate) fn invalid(message: String) -> anyhow::Error {
    Refused {
        code: SessionCode::InvalidTarget,
        message,
    }
    .into()
}

/// The space the client's working directory is in, else its scope's, if
/// any.
pub(crate) async fn here<D: Daemon>(context: &Context<D>) -> anyhow::Result<Option<SpaceSelector>> {
    match resolved(context, Current::Space).await {
        Ok(resolved) => Ok(match resolved.entity {
            Entity::Space { id, .. } => Some(SpaceSelector::Id(id)),
            _ => None,
        }),
        Err(error) if names_nothing(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The checkout of the registered repository the client's working
/// directory is in, if any.
pub(crate) async fn checkout_here<D: Daemon>(
    context: &Context<D>,
) -> anyhow::Result<Option<ItemContext>> {
    match resolved(context, Current::Repository).await {
        Ok(resolved) => Ok(match resolved.entity {
            Entity::Repository { id, .. } => Some(ItemContext::Checkout(id)),
            _ => None,
        }),
        Err(error) if names_nothing(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether `error` is the daemon's answer that a selector names nothing.
fn names_nothing(error: &anyhow::Error) -> bool {
    (error.downcast_ref::<RemoteError>()).is_some_and(|remote| remote.code == ErrorCode::NotFound)
}

/// [`space`] of `selector`, else the caller's own space: its scope's, or
/// the one its working directory is in.
pub(crate) async fn own_space<D: Daemon>(
    context: &Context<D>,
    selector: Option<SpaceSelector>,
) -> anyhow::Result<SpaceSelector> {
    space(
        context,
        selector.unwrap_or(SpaceSelector::Current(Current::Innermost)),
    )
    .await
}

/// The joined machine `named` names by its number, name or ID, else this
/// one, which `m.` also names.
pub(crate) fn machine(named: Option<String>) -> Option<String> {
    let selector = named?.parse::<shoal_protocol::hub::MachineSelector>();
    selector.unwrap_or_else(|never| match never {}).named()
}

/// The issue, PR or CI run `text` names and its kind, as an item request
/// takes it: a selector without its repository, such as `i7`, by its
/// number in the repository the request acts in, and any other selector,
/// `pr.` or a URL by the item's URL.
pub(crate) async fn item_input<D: Daemon>(
    context: &Context<D>,
    text: &str,
) -> anyhow::Result<(LinkKind, ItemInput)> {
    if let Ok(selector) = text.parse::<Selector>()
        && let Some((kind, item)) = repository_item(selector)
        && item.repository.is_none()
    {
        return Ok((kind, ItemInput::Number(item.number)));
    }
    let url = item(context, text, None).await?;
    Ok((url.kind(), ItemInput::Url(url)))
}

fn repository_item(selector: Selector) -> Option<(LinkKind, RepositoryItem)> {
    match selector {
        Selector::Issue(item) => Some((LinkKind::Issue, item)),
        Selector::Pr(item) => Some((LinkKind::Pr, item)),
        Selector::Ci(item) => Some((LinkKind::Ci, item)),
        _ => None,
    }
}

/// The blocker `text` names, resolved from the client's working
/// directory; a PR's or CI run's selector without its repository names one
/// of the repository of `space`. Text that names no blocker fails with
/// `invalid_target`.
pub(crate) async fn blocker<D: Daemon>(
    context: &Context<D>,
    text: String,
    space: &SpaceSelector,
) -> anyhow::Result<Blocker> {
    let directory = context.directory().map(ToOwned::to_owned);
    let resolved = async {
        let text = blockers::current_text(&context.daemon, text, directory).await?;
        let named = NamedBlocker::parse(&text).map_err(|error| invalid(format!("{error:#}")))?;
        blockers::resolved(&context.daemon, named, Some(space.clone())).await
    };
    resolved.await.map_err(wrong_kind)
}

/// The issue, PR or CI run `text` names: its URL, its selector, whose
/// repository an item of the repository of `space`, else of the caller's
/// own space, may leave out, or `pr.` for the PR of the client's working
/// directory.
pub(crate) async fn item<D: Daemon>(
    context: &Context<D>,
    text: &str,
    space: Option<&SpaceSelector>,
) -> anyhow::Result<ItemRef> {
    if IssueInput::parse(text) == IssueInput::Url {
        return text.parse().map_err(|error| invalid(format!("{error:#}")));
    }
    let named = async {
        match Current::parse(text) {
            Some(current) => {
                let current = current.map_err(|refusal| invalid(refusal.to_string()))?;
                let directory = context.directory().map(ToOwned::to_owned);
                named_items::current(&context.daemon, current, directory).await
            }
            None => {
                let selector: Selector = text
                    .parse()
                    .map_err(|error| invalid(format!("{error:#}")))?;
                named_items::selected(&context.daemon, selector, space.cloned()).await
            }
        }
    };
    named.await.map_err(wrong_kind)
}

/// `error` as `invalid_target` where the text named the wrong kind of
/// thing.
fn wrong_kind(error: anyhow::Error) -> anyhow::Error {
    match error.downcast::<named_items::WrongKind>() {
        Ok(wrong) => invalid(wrong.0),
        Err(error) => error,
    }
}
