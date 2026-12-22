use std::path::PathBuf;

use anyhow::Result;
use shoal_protocol::{
    entities::Entity,
    forge::IssueInput,
    progress::{Blocker, NamedBlocker},
    space_names::SpaceSelector,
};
use shoal_selectors::Current;

use crate::{connection::Daemon, spaces};

/// A blocker's text that names something no blocker can be.
#[derive(Debug)]
pub struct WrongKind(pub String);

impl std::fmt::Display for WrongKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WrongKind {}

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
    let resolved = spaces::resolve_current(daemon, current, directory).await?;
    match (current, resolved.entity) {
        (Current::Pr, Entity::Item { url }) => Ok(url.to_string()),
        (Current::Pr, _) => Err(WrongKind(format!(
            "`{current}` names {}, which is no issue, PR or CI run",
            resolved.selector
        ))
        .into()),
        (_, Entity::Space { id, .. }) => Ok(id.to_string()),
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
    let resolved = spaces::resolve(daemon, selector, space).await?;
    match resolved.entity {
        Entity::Item { url } => Ok(url.into()),
        _ => Err(WrongKind(format!("{selector} names no issue, PR or CI run")).into()),
    }
}
