use std::path::PathBuf;

use anyhow::Result;
use shoal_protocol::{
    entities::Entity,
    forge::IssueInput,
    progress::{Blocker, NamedBlocker},
    space_names::SpaceSelector,
};
use shoal_selectors::Current;

use crate::{
    connection::Daemon,
    named_items::{self, WrongKind},
    spaces,
};

/// `text` with a selector of what `directory` is in, such as `.` or
/// `pr.`, replaced by the space's ID or the PR's URL; any other text as
/// given.
pub async fn current_text(
    daemon: &impl Daemon,
    text: String,
    directory: Option<PathBuf>,
) -> Result<String> {
    if IssueInput::parse(&text) == IssueInput::Url {
        return Ok(text);
    }
    let Some(current) = NamedBlocker::POSITION.parse_current(&text).transpose()? else {
        return Ok(text);
    };
    if current == Current::Pr {
        let url = named_items::current(daemon, current, directory).await?;
        return Ok(url.to_string());
    }
    let resolved = spaces::resolve_current(daemon, current, directory).await?;
    match resolved.entity {
        Entity::Space { id, .. } => Ok(id.to_string()),
        _ => Err(WrongKind(format!(
            "`{current}` names {} here, where a space belongs: name one, such as s12",
            resolved.selector
        ))
        .into()),
    }
}

/// The blocker `named` names: a PR's or CI run's selector, or one that
/// names its repository, resolves to the item's URL, in the repository of
/// `space`, else of the caller's own space.
pub async fn resolved(
    daemon: &impl Daemon,
    named: NamedBlocker,
    space: Option<SpaceSelector>,
) -> Result<Blocker> {
    let selector = match named {
        NamedBlocker::Blocker(blocker) => return Ok(blocker),
        NamedBlocker::Resolve(selector) => selector,
    };
    Ok(named_items::selected(daemon, selector, space).await?.into())
}
