use std::path::PathBuf;

use anyhow::Result;
use shoal_protocol::{
    entities::{Entity, Resolved},
    forge::items::reference::ItemRef,
    space_names::SpaceSelector,
};
use shoal_selectors::{Current, Selector};

use crate::{connection::Daemon, spaces};

/// Text that names something other than what its place takes, such as a
/// space where an issue, PR or CI run belongs.
#[derive(Debug)]
pub struct WrongKind(pub String);

impl std::fmt::Display for WrongKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WrongKind {}

/// The issue, PR or CI run `selector` names; an item selector without its
/// repository names one of the repository of `space`, else of the caller's
/// own space.
pub async fn selected(
    daemon: &impl Daemon,
    selector: Selector,
    space: Option<SpaceSelector>,
) -> Result<ItemRef> {
    let resolved = spaces::resolve(daemon, selector, space).await?;
    item(resolved, &selector.to_string())
}

/// The issue, PR or CI run `current`, such as `pr.`, names from
/// `directory`.
pub async fn current(
    daemon: &impl Daemon,
    current: Current,
    directory: Option<PathBuf>,
) -> Result<ItemRef> {
    let resolved = spaces::resolve_current(daemon, current, directory).await?;
    item(resolved, &format!("`{current}`"))
}

fn item(resolved: Resolved, named: &str) -> Result<ItemRef> {
    match resolved.entity {
        Entity::Item { url } => Ok(url),
        _ => Err(WrongKind(format!(
            "{named} names {}, which is no issue, PR or CI run",
            resolved.selector
        ))
        .into()),
    }
}
