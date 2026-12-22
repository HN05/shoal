//! The selectors of what the client's working directory is in, such as `.`
//! for its space, resolved from that directory as the CLI resolves them
//! before a request names the space.
use shoal_client::{blockers, connection::Daemon, spaces};
use shoal_protocol::{
    entities::{Entity, Resolved},
    progress::{Blocker, NamedBlocker},
    references::WrittenIn,
    space_names::SpaceSelector,
};
use shoal_selectors::Current;

use crate::{
    failures::{Refused, SessionCode},
    session::Context,
};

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

fn invalid(message: String) -> anyhow::Error {
    Refused {
        code: SessionCode::InvalidTarget,
        message,
    }
    .into()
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
    resolved
        .await
        .map_err(|error| match error.downcast::<blockers::WrongKind>() {
            Ok(wrong) => invalid(wrong.0),
            Err(error) => error,
        })
}
