//! Blockers that commands name by selector, which the daemon resolves.
use anyhow::{Result, bail};
use shoal_protocol::entities::Entity;
use shoal_protocol::forge::items::reference::ItemInput;
use shoal_protocol::progress::{Blocker, NamedBlocker};
use shoal_protocol::space_names::SpaceSelector;

use crate::cli::context::Context;

/// The blocker `named` names: a PR's or CI run's selector, or one that
/// names its repository, resolves to the item's URL, in the repository of
/// `space`, else of the caller's own space.
pub(super) async fn resolved(
    ctx: &Context,
    named: NamedBlocker,
    space: Option<&SpaceSelector>,
) -> Result<Blocker> {
    let selector = match named {
        NamedBlocker::Blocker(blocker) => return Ok(blocker),
        NamedBlocker::Resolve(selector) => selector,
    };
    let resolved = crate::client::spaces::resolve(&ctx.paths, selector, space.cloned()).await?;
    match resolved.entity {
        Entity::Item { url } => Ok(url.into()),
        _ => bail!("{selector} names no issue, PR or CI run"),
    }
}

/// Each blocker a launch's `--add-blocker` names, as the text the launch
/// carries. A selector that names its repository becomes the item's URL;
/// the daemon resolves one without it in the launch's repository.
pub(super) async fn resolved_texts(ctx: &Context, named: Vec<String>) -> Result<Vec<String>> {
    let mut texts = Vec::new();
    for text in named {
        texts.push(match NamedBlocker::parse(&text)? {
            NamedBlocker::Resolve(selector) if selector.owner_number().is_none() => text,
            NamedBlocker::Blocker(_) => text,
            named => match resolved(ctx, named, None).await? {
                Blocker::Issue(ItemInput::Url(url)) | Blocker::Pr(url) | Blocker::CiRun(url) => {
                    url.to_string()
                }
                blocker => bail!("{text} resolved to {blocker:?}"),
            },
        });
    }
    Ok(texts)
}
