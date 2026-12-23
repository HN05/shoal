use anyhow::Result;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::views::ItemSelector;

use crate::daemon::Daemon;
use crate::resolution::Context;
use crate::sets::graph;

/// How the space `context` names the issue, PR or CI run at each of
/// `urls`, leaving out those of a repository that no machine registers.
pub async fn item_selectors(
    daemon: &dyn Daemon,
    context: Option<&SpaceId>,
    urls: impl IntoIterator<Item = ItemRef>,
) -> Result<Vec<ItemSelector>> {
    let context = Context::of(daemon, context).await?;
    let registered = daemon.repositories().registered().await?.members;
    Ok((urls.into_iter())
        .filter_map(|url| {
            let number = graph::repository_of(&registered, &url)?;
            let item = graph::item_candidate(number, url.clone(), Vec::new());
            let selector = context.reader.read(item.selector);
            Some(ItemSelector { url, selector })
        })
        .collect())
}

#[cfg(test)]
mod tests;
